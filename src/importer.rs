use anyhow::{anyhow, Context, Result};
use flate2::read::MultiGzDecoder;
use std::{fs::File, io::{BufRead, BufReader, Read}, path::Path, sync::{Arc, Mutex, atomic::{AtomicBool, AtomicU64, Ordering}}};

use crate::{database::Database, model::ImportStats, normalize::{normalize_address, normalize_opaque20_hex, normalize_p2pkh}};

const BATCH_SIZE: usize = 20_000;
const MAX_LINE_BYTES: usize = 8 * 1024 * 1024;

// Only these JSON/CSV columns contain searchable addresses. "value" is
// application metadata; private keys and WIF must never enter the address index.
const ADDRESS_FIELDS: &[&str] = &[
    "address",
    "legacy",
    "legacy_uncompressed",
    "nested_segwit",
    "native_segwit",
];

pub fn import_file(db: &mut Database, path: &Path, source_name: &str) -> Result<ImportStats> {
    import_file_with_progress(db, path, source_name, Arc::new(Mutex::new(ImportStats::default())), Arc::new(AtomicBool::new(false)))
}

pub fn import_file_with_progress(
    db: &mut Database,
    path: &Path,
    source_name: &str,
    progress: Arc<Mutex<ImportStats>>,
    cancel: Arc<AtomicBool>,
) -> Result<ImportStats> {
    let path_text = path.to_string_lossy().to_string();
    let bytes_total = std::fs::metadata(path).map(|m|m.len()).unwrap_or(0);
    let file = File::open(path).with_context(|| format!("open {}", path.display()))?;
    let byte_counter = Arc::new(AtomicU64::new(0));
    let counted_file = CountingReader { inner: file, count: Arc::clone(&byte_counter) };
    let mut probe = BufReader::new(counted_file);
    // Peek without consuming the gzip header; the decoder must receive the
    // complete stream starting at byte zero.
    let is_gzip = probe.fill_buf()?.starts_with(&[0x1f, 0x8b]);
    let file_name = path.file_name().and_then(|s| s.to_str()).unwrap_or("").to_ascii_lowercase();
    if file_name.ends_with(".gz") && !is_gzip {
        return Err(anyhow!("file has .gz extension but GZIP signature is missing"));
    }
    let chained: Box<dyn Read> = if is_gzip {
        Box::new(MultiGzDecoder::new(probe))
    } else {
        Box::new(probe)
    };
    let logical_name = file_name.strip_suffix(".gz").unwrap_or(&file_name);
    let format = if logical_name.ends_with(".jsonl") || logical_name.ends_with(".ndjson") {
        Format::Jsonl
    } else if logical_name.ends_with(".tsv") {
        Format::Delimited(b'\t')
    } else if logical_name.ends_with(".csv") {
        Format::Delimited(b',')
    } else if logical_name.ends_with(".bin") {
        Format::Binary20
    } else if logical_name.ends_with(".hex") {
        Format::HexLines
    } else if logical_name.ends_with(".txt") {
        Format::Text
    } else {
        return Err(anyhow!("unsupported file extension; expected CSV, TSV, JSONL, TXT, HEX, or BIN (optionally GZIP)"));
    };
    let source_id = db.create_source(source_name, &path_text)?;
    let mut stats = ImportStats { source_id, bytes_total, message: "Import running".into(), ..Default::default() };
    publish_progress(&stats, &progress, &byte_counter);
    let import_result = match format {
        Format::Delimited(delim) => import_delimited(db, source_id, chained, delim, &mut stats, &progress, &byte_counter, &cancel),
        Format::Jsonl => import_jsonl(db, source_id, chained, &mut stats, &progress, &byte_counter, &cancel),
        Format::Binary20 => import_binary20(db, source_id, chained, &mut stats, &progress, &byte_counter, &cancel),
        Format::HexLines | Format::Text => import_lines(db, source_id, chained, format, &mut stats, &progress, &byte_counter, &cancel),
    };
    if let Err(error) = import_result {
        db.delete_source(source_id)?;
        stats.bytes_read=byte_counter.load(Ordering::Relaxed);
        stats.records_inserted=0;
        stats.duplicates=0;
        stats.finished=true;
        stats.message=format!("Import stopped: {error}");
        publish_progress(&stats,&progress,&byte_counter);
        return Err(error);
    }
    stats.bytes_read = byte_counter.load(Ordering::Relaxed);
    publish_progress(&stats, &progress, &byte_counter);
    db.optimize()?;
    stats.finished = true;
    stats.message = "Import complete".into();
    publish_progress(&stats, &progress, &byte_counter);
    Ok(stats)
}

struct CountingReader<R> {
    inner: R,
    count: Arc<AtomicU64>,
}

impl<R: Read> Read for CountingReader<R> {
    fn read(&mut self, buffer: &mut [u8]) -> std::io::Result<usize> {
        let bytes = self.inner.read(buffer)?;
        self.count.fetch_add(bytes as u64, Ordering::Relaxed);
        Ok(bytes)
    }
}

fn publish_progress(stats:&ImportStats, progress:&Arc<Mutex<ImportStats>>, bytes:&Arc<AtomicU64>) {
    let mut snapshot=stats.clone();
    snapshot.bytes_read=bytes.load(Ordering::Relaxed);
    if let Ok(mut current)=progress.lock(){*current=snapshot;}
}

#[derive(Clone, Copy)]
enum Format { Delimited(u8), Jsonl, Binary20, HexLines, Text }

fn push_row(db:&mut Database, source:i64, batch:&mut Vec<(String,String,u64,String)>, stats:&mut ImportStats) -> Result<()> {
    if batch.len() >= BATCH_SIZE {
        let (i,d)=db.insert_batch(source,batch)?;
        stats.records_inserted += i; stats.duplicates += d; batch.clear();
    }
    Ok(())
}
fn flush(db:&mut Database, source:i64, batch:&mut Vec<(String,String,u64,String)>, stats:&mut ImportStats)->Result<()> {
    if !batch.is_empty() {
        let (i,d)=db.insert_batch(source,batch)?;
        stats.records_inserted += i; stats.duplicates += d; batch.clear();
    }
    Ok(())
}
fn add_values(db:&mut Database, source:i64, batch:&mut Vec<(String,String,u64,String)>, stats:&mut ImportStats,
              raw:&str, no:u64, field:&str)->Result<()> {
    stats.records_read += 1;
    let normalized = if field.starts_with("opaque20_") {
        normalize_opaque20_hex(raw)
    } else if field == "text" {
        normalize_p2pkh(raw)
    } else {
        normalize_address(raw)
    };
    if let Some(v) = normalized {
        batch.push((v, raw.trim().to_string(), no, field.to_string()));
        push_row(db, source, batch, stats)?;
    } else if field == "text" {
        stats.errors += 1;
        db.add_error(source,no,"invalid Base58Check P2PKH address")?;
    }
    Ok(())
}

fn read_bounded_line<R:BufRead>(reader:&mut R,line:&mut Vec<u8>)->std::io::Result<Option<bool>> {
    line.clear();
    let mut saw_any=false;
    let mut too_long=false;
    loop {
        let available=reader.fill_buf()?;
        if available.is_empty() {
            return Ok(if saw_any {Some(!too_long)} else {None});
        }
        let take=available.iter().position(|b|*b==b'\n').map(|i|i+1).unwrap_or(available.len());
        saw_any=true;
        if !too_long {
            let room=(MAX_LINE_BYTES+1).saturating_sub(line.len());
            line.extend_from_slice(&available[..take.min(room)]);
            if line.len()>MAX_LINE_BYTES { too_long=true; line.clear(); }
        }
        let ended=available[take-1]==b'\n';
        reader.consume(take);
        if ended { return Ok(Some(!too_long)); }
    }
}

fn import_lines<R:Read>(db:&mut Database,source:i64,reader:R,fmt:Format,stats:&mut ImportStats,progress:&Arc<Mutex<ImportStats>>,bytes:&Arc<AtomicU64>,cancel:&Arc<AtomicBool>)->Result<()> {
    let mut reader=BufReader::with_capacity(1024*1024,reader);
    let mut line=Vec::with_capacity(4096);
    let mut batch=Vec::with_capacity(BATCH_SIZE);
    let mut no=0u64;
    loop {
        if cancel.load(Ordering::Relaxed) { return Err(anyhow!("import cancelled by user")); }
        let Some(valid_line)=read_bounded_line(&mut reader,&mut line)? else {break};
        no+=1;
        if no % 4096 == 0 { publish_progress(stats,progress,bytes); }
        if !valid_line { stats.errors+=1; db.add_error(source,no,"line exceeds 8 MiB")?; continue; }
        let s=String::from_utf8_lossy(&line);
        let value=s.trim();
        if value.is_empty(){continue}
        match fmt {
            Format::HexLines => {
                if normalize_opaque20_hex(value).is_some() {
                    add_values(db,source,&mut batch,stats,value,no,"opaque20_hex")?;
                } else { stats.errors+=1; db.add_error(source,no,"expected exactly 40 hexadecimal characters")?; }
            },
            _ => add_values(db,source,&mut batch,stats,value,no,"text")?,
        }
    }
    flush(db,source,&mut batch,stats)?;
    publish_progress(stats,progress,bytes);
    Ok(())
}
fn import_binary20<R:Read>(db:&mut Database,source:i64,mut reader:R,stats:&mut ImportStats,progress:&Arc<Mutex<ImportStats>>,bytes:&Arc<AtomicU64>,cancel:&Arc<AtomicBool>)->Result<()> {
    let mut buf=vec![0u8;20*4096];
    let mut batch=Vec::with_capacity(BATCH_SIZE);
    let mut carry=Vec::new();
    let mut no=0u64;
    loop {
        if cancel.load(Ordering::Relaxed) { return Err(anyhow!("import cancelled by user")); }
        let n=reader.read(&mut buf)?;
        if n==0 {break}
        carry.extend_from_slice(&buf[..n]);
        let full=carry.len()/20*20;
        for chunk in carry[..full].chunks_exact(20) {
            no+=1;
            let raw=hex::encode(chunk);
            add_values(db,source,&mut batch,stats,&raw,no,"opaque20_bin")?;
        }
        carry.drain(..full);
        publish_progress(stats,progress,bytes);
    }
    if !carry.is_empty(){stats.errors+=1;db.add_error(source,no+1,"trailing partial 20-byte record")?;}
    flush(db,source,&mut batch,stats)?;
    publish_progress(stats,progress,bytes);
    Ok(())
}
fn import_jsonl<R:Read>(db:&mut Database,source:i64,reader:R,stats:&mut ImportStats,progress:&Arc<Mutex<ImportStats>>,bytes:&Arc<AtomicU64>,cancel:&Arc<AtomicBool>)->Result<()> {
    let mut reader=BufReader::with_capacity(1024*1024,reader);
    let mut line=Vec::new();
    let mut batch=Vec::with_capacity(BATCH_SIZE);
    let mut no=0u64;
    loop {
        if cancel.load(Ordering::Relaxed) { return Err(anyhow!("import cancelled by user")); }
        let Some(valid_line)=read_bounded_line(&mut reader,&mut line)? else {break};
        no+=1;
        if no % 4096 == 0 { publish_progress(stats,progress,bytes); }
        if !valid_line {stats.errors+=1;db.add_error(source,no,"JSONL line exceeds 8 MiB")?;continue}
        if line.iter().all(|b|b.is_ascii_whitespace()){continue}
        let parsed:serde_json::Value=match serde_json::from_slice(&line){
            Ok(v)=>v,Err(e)=>{stats.errors+=1;db.add_error(source,no,&format!("invalid JSON: {e}"))?;continue}
        };
        stats.records_read+=1;
        let mut found=false;
        if let Some(obj)=parsed.as_object(){
            for field in ADDRESS_FIELDS {
                if let Some(v)=obj.get(*field).and_then(|v|v.as_str()){
                    found=true;
                    if let Some(norm)=normalize_address(v) {
                        batch.push((norm,v.trim().to_string(),no,(*field).to_string()));
                        push_row(db,source,&mut batch,stats)?;
                    } else if !v.trim().is_empty() {
                        stats.errors+=1;
                        db.add_error(source,no,&format!("invalid Bitcoin address in field {field}"))?;
                    }
                }
            }
        }
        if !found { stats.errors+=1; db.add_error(source,no,"no supported address fields in JSON object")?; }
    }
    flush(db,source,&mut batch,stats)?;
    publish_progress(stats,progress,bytes);
    Ok(())
}
fn import_delimited<R:Read>(db:&mut Database,source:i64,reader:R,delimiter:u8,stats:&mut ImportStats,progress:&Arc<Mutex<ImportStats>>,bytes:&Arc<AtomicU64>,cancel:&Arc<AtomicBool>)->Result<()> {
    let mut rdr=csv::ReaderBuilder::new().delimiter(delimiter).flexible(true).from_reader(reader);
    let headers=rdr.headers()?.clone();
    let indexes:Vec<(usize,String)>=headers.iter().enumerate()
        .filter(|(_,h)|ADDRESS_FIELDS.contains(&h.trim().to_ascii_lowercase().as_str()))
        .map(|(i,h)|(i,h.to_string())).collect();
    if indexes.is_empty() {
        return Err(anyhow!("no searchable address columns found; expected address/legacy/legacy_uncompressed/nested_segwit/native_segwit"));
    }
    let mut batch=Vec::with_capacity(BATCH_SIZE);
    for (idx,row) in rdr.records().enumerate(){
        if cancel.load(Ordering::Relaxed) { return Err(anyhow!("import cancelled by user")); }
        let no=idx as u64+1;
        if no % 4096 == 0 { publish_progress(stats,progress,bytes); }
        match row {
            Ok(record)=>{
                stats.records_read+=1;
                for (i,field) in &indexes {
                    if let Some(v)=record.get(*i) {
                        if let Some(norm)=normalize_address(v){
                            batch.push((norm,v.trim().to_string(),no,field.clone()));
                            push_row(db,source,&mut batch,stats)?;
                        } else if !v.trim().is_empty() {
                            stats.errors+=1;
                            db.add_error(source,no,&format!("invalid Bitcoin address in field {field}"))?;
                        }
                    }
                }
            },
            Err(e)=>{stats.errors+=1;db.add_error(source,no,&e.to_string())?;}
        }
    }
    flush(db,source,&mut batch,stats)?;
    publish_progress(stats,progress,bytes);
    Ok(())
}


#[cfg(test)]
mod bounded_reader_tests {
    use super::*;
    #[test]
    fn oversized_line_is_discarded_without_consuming_the_next_line() {
        let mut input=vec![b'x';MAX_LINE_BYTES+128];
        input.extend_from_slice(b"\nvalid\n");
        let mut reader=BufReader::new(input.as_slice());
        let mut line=Vec::new();
        assert_eq!(read_bounded_line(&mut reader,&mut line).unwrap(),Some(false));
        assert!(line.is_empty());
        assert_eq!(read_bounded_line(&mut reader,&mut line).unwrap(),Some(true));
        assert_eq!(String::from_utf8(line).unwrap(),"valid\n");
    }
}
