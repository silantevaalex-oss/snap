use anyhow::{anyhow, Context, Result};
use flate2::read::GzDecoder;
use std::{fs::File, io::{BufRead, BufReader, Read}, path::Path};

use crate::{database::Database, model::ImportStats, normalize::normalize_value};

const BATCH_SIZE: usize = 20_000;
const MAX_LINE_BYTES: usize = 8 * 1024 * 1024;

pub fn import_file(db: &mut Database, path: &Path, source_name: &str) -> Result<ImportStats> {
    let path_text = path.to_string_lossy().to_string();
    let source_id = db.create_source(source_name, &path_text)?;
    let file = File::open(path).with_context(|| format!("open {}", path.display()))?;
    let mut magic = [0u8; 2];
    let mut probe = BufReader::new(file);
    let n = probe.read(&mut magic)?;
    let chained: Box<dyn Read> = if n == 2 && magic == [0x1f,0x8b] {
        Box::new(GzDecoder::new(probe))
    } else {
        Box::new(probe)
    };
    let ext = path.file_name().and_then(|s|s.to_str()).unwrap_or("").to_ascii_lowercase();
    let format = if ext.contains(".jsonl") || ext.ends_with(".ndjson") { Format::Jsonl }
        else if ext.ends_with(".tsv") || ext.contains(".tsv.") { Format::Delimited(b'\t') }
        else if ext.ends_with(".csv") || ext.contains(".csv.") { Format::Delimited(b',') }
        else if ext.ends_with(".bin") || ext.contains(".bin.") { Format::Binary20 }
        else if ext.ends_with(".hex") || ext.contains(".hex.") { Format::HexLines }
        else { Format::Text };
    let mut stats = ImportStats { source_id, message: "Import running".into(), ..Default::default() };
    match format {
        Format::Delimited(delim) => import_delimited(db, source_id, chained, delim, &mut stats)?,
        Format::Jsonl => import_jsonl(db, source_id, chained, &mut stats)?,
        Format::Binary20 => import_binary20(db, source_id, chained, &mut stats)?,
        Format::HexLines | Format::Text => import_lines(db, source_id, chained, format, &mut stats)?,
    }
    db.optimize()?;
    stats.finished = true;
    stats.message = "Import complete".into();
    Ok(stats)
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
    if let Some(v)=normalize_value(raw) {
        batch.push((v,raw.trim().to_string(),no,field.to_string()));
        push_row(db,source,batch,stats)?;
    }
    Ok(())
}
fn import_lines<R:Read>(db:&mut Database,source:i64,reader:R,fmt:Format,stats:&mut ImportStats)->Result<()> {
    let mut reader=BufReader::with_capacity(1024*1024,reader);
    let mut line=Vec::with_capacity(4096);
    let mut batch=Vec::with_capacity(BATCH_SIZE);
    let mut no=0u64;
    loop {
        line.clear();
        let n=reader.read_until(b'\n',&mut line)?;
        if n==0 {break}
        no+=1;
        if line.len()>MAX_LINE_BYTES { stats.errors+=1; db.add_error(source,no,"line exceeds 8 MiB")?; continue; }
        let s=String::from_utf8_lossy(&line);
        let value=s.trim();
        if value.is_empty(){continue}
        match fmt {
            Format::HexLines => {
                if value.len()==40 && value.bytes().all(|b|b.is_ascii_hexdigit()) {
                    add_values(db,source,&mut batch,stats,value,no,"opaque20_hex")?;
                } else { stats.errors+=1; db.add_error(source,no,"expected exactly 40 hexadecimal characters")?; }
            },
            _ => add_values(db,source,&mut batch,stats,value,no,"text")?,
        }
    }
    flush(db,source,&mut batch,stats)
}
fn import_binary20<R:Read>(db:&mut Database,source:i64,mut reader:R,stats:&mut ImportStats)->Result<()> {
    let mut buf=vec![0u8;20*4096];
    let mut batch=Vec::with_capacity(BATCH_SIZE);
    let mut carry=Vec::new();
    let mut no=0u64;
    loop {
        let n=reader.read(&mut buf)?;
        if n==0 {break}
        stats.bytes_read+=n as u64;
        carry.extend_from_slice(&buf[..n]);
        let full=carry.len()/20*20;
        for chunk in carry[..full].chunks_exact(20) {
            no+=1;
            let raw=hex::encode(chunk);
            add_values(db,source,&mut batch,stats,&raw,no,"opaque20_bin")?;
        }
        carry.drain(..full);
    }
    if !carry.is_empty(){stats.errors+=1;db.add_error(source,no+1,"trailing partial 20-byte record")?;}
    flush(db,source,&mut batch,stats)
}
fn import_jsonl<R:Read>(db:&mut Database,source:i64,reader:R,stats:&mut ImportStats)->Result<()> {
    let mut reader=BufReader::with_capacity(1024*1024,reader);
    let mut line=Vec::new();
    let mut batch=Vec::with_capacity(BATCH_SIZE);
    let mut no=0u64;
    // Only address-bearing fields are indexed. `value` is dataset metadata;
        // WIF/private-key fields are secrets/key material, not addresses.\n        let fields=["address","legacy","legacy_uncompressed","nested_segwit","native_segwit"];
    loop {
        line.clear();
        if reader.read_until(b'\n',&mut line)?==0 {break}
        no+=1;
        if line.len()>MAX_LINE_BYTES {stats.errors+=1;db.add_error(source,no,"JSONL line exceeds 8 MiB")?;continue}
        if line.iter().all(|b|b.is_ascii_whitespace()){continue}
        let parsed:serde_json::Value=match serde_json::from_slice(&line){
            Ok(v)=>v,Err(e)=>{stats.errors+=1;db.add_error(source,no,&format!("invalid JSON: {e}"))?;continue}
        };
        stats.records_read+=1;
        let mut found=false;
        if let Some(obj)=parsed.as_object(){
            for field in fields {
                if let Some(v)=obj.get(field).and_then(|v|v.as_str()){
                    found=true;
                    if let Some(norm)=normalize_value(v) {
                        batch.push((norm,v.trim().to_string(),no,field.to_string()));
                        push_row(db,source,&mut batch,stats)?;
                    }
                }
            }
        }
        if !found { stats.errors+=1; db.add_error(source,no,"no supported string fields in JSON object")?; }
    }
    flush(db,source,&mut batch,stats)
}
fn import_delimited<R:Read>(db:&mut Database,source:i64,reader:R,delimiter:u8,stats:&mut ImportStats)->Result<()> {
    let mut rdr=csv::ReaderBuilder::new().delimiter(delimiter).flexible(true).from_reader(reader);
    let headers=rdr.headers()?.clone();
    // Never index numeric/value metadata or WIF/private-key material as addresses.
    let searchable=["address","legacy","legacy_uncompressed","nested_segwit","native_segwit"];
    let indexes:Vec<(usize,String)>=headers.iter().enumerate()
        .filter(|(_,h)|searchable.contains(&h.trim().to_ascii_lowercase().as_str()))
        .map(|(i,h)|(i,h.to_string())).collect();
    let mut batch=Vec::with_capacity(BATCH_SIZE);
    for (idx,row) in rdr.records().enumerate(){
        let no=idx as u64+1;
        match row {
            Ok(record)=>{
                stats.records_read+=1;
                for (i,field) in &indexes {
                    if let Some(v)=record.get(*i) {
                        if let Some(norm)=normalize_value(v){
                            batch.push((norm,v.trim().to_string(),no,field.clone()));
                            push_row(db,source,&mut batch,stats)?;
                        }
                    }
                }
            },
            Err(e)=>{stats.errors+=1;db.add_error(source,no,&e.to_string())?;}
        }
    }
    if indexes.is_empty(){return Err(anyhow!("no searchable columns found; expected address/legacy/legacy_uncompressed/nested_segwit/native_segwit columns"))}
    flush(db,source,&mut batch,stats)
}


#[cfg(test)]
mod address_field_tests {
    use super::*;
    use std::io::Cursor;

    #[test]
    fn jsonl_indexes_addresses_but_not_value_or_wif() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("test.sqlite");
        let mut db = Database::open(&path).unwrap();
        let source = db.create_source("fixture", "memory").unwrap();
        let input = br#"{"local_id":"x1","value":"123.45","priv_hex":"deadbeef","wif_compressed":"L1abc","address":"1BoatSLRHtKNngkdXEeobR76b53LETtpyT"}"#;
        let mut stats = ImportStats::default();
        import_jsonl(&mut db, source, Cursor::new(input), &mut stats).unwrap();

        let count: i64 = db.conn.query_row(
            "SELECT COUNT(*) FROM records WHERE source_id=?1", [source], |row| row.get(0)
        ).unwrap();
        let address_count: i64 = db.conn.query_row(
            "SELECT COUNT(*) FROM records WHERE source_id=?1 AND value=?2",
            rusqlite::params![source, "1BoatSLRHtKNngkdXEeobR76b53LETtpyT"], |row| row.get(0)
        ).unwrap();
        assert_eq!(count, 1);
        assert_eq!(address_count, 1);
    }

    #[test]
    fn delimited_import_excludes_value_and_wif_columns() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("test.sqlite");
        let mut db = Database::open(&path).unwrap();
        let source = db.create_source("fixture", "memory").unwrap();
        let input = b"address,value,wif\n1BoatSLRHtKNngkdXEeobR76b53LETtpyT,999,L1abc\\n";
        let mut stats = ImportStats::default();
        import_delimited(&mut db, source, Cursor::new(input), b',', &mut stats).unwrap();

        let count: i64 = db.conn.query_row(
            "SELECT COUNT(*) FROM records WHERE source_id=?1", [source], |row| row.get(0)
        ).unwrap();
        assert_eq!(count, 1);
    }
}
