use anyhow::{anyhow, Context, Result};
use flate2::read::MultiGzDecoder;
use sha2::{Digest, Sha256};
use crossbeam_channel::{bounded, Sender};
use std::thread;
use std::sync::atomic::AtomicUsize;
use std::time::Duration;
use std::{fs::File, io::{BufRead, BufReader, Read}, path::Path, sync::{Arc, Mutex, atomic::{AtomicBool, AtomicU64, Ordering}}};

use crate::{database::Database, model::ImportStats, normalize::{normalize_address, normalize_opaque20_hex}};

static BATCH_SIZE: AtomicUsize = AtomicUsize::new(10_000);
static QUEUE_BATCHES: AtomicUsize = AtomicUsize::new(2);
static MIN_FREE_SPACE_BYTES: AtomicU64 = AtomicU64::new(256 * 1024 * 1024);
static CPU_LIMIT_PERCENT: AtomicUsize = AtomicUsize::new(100);

/// Apply bounded laptop resource limits before starting an import.
pub fn set_resource_limits(batch_rows: usize, queue_batches: usize, memory_limit_mib: usize, reserve_mib: u64, cpu_percent: usize) {
    let queue = queue_batches.clamp(1, 4);
    let budget_rows = memory_limit_mib.clamp(32, 256) * 1024 * 1024 / ((queue + 1) * 512);
    BATCH_SIZE.store(batch_rows.clamp(1_000, 20_000).min(budget_rows.max(1_000)), Ordering::Relaxed);
    QUEUE_BATCHES.store(queue, Ordering::Relaxed);
    MIN_FREE_SPACE_BYTES.store(reserve_mib.clamp(256, 8192) * 1024 * 1024, Ordering::Relaxed);
    CPU_LIMIT_PERCENT.store(cpu_percent.clamp(25, 100), Ordering::Relaxed);
}

fn batch_size() -> usize { BATCH_SIZE.load(Ordering::Relaxed) }
fn throttle_parser(record_no: u64) {
    let percent = CPU_LIMIT_PERCENT.load(Ordering::Relaxed);
    if percent < 100 && record_no.is_multiple_of(1000) {
        let pause_ms = (100 - percent) * 20 / percent.max(1);
        thread::sleep(Duration::from_millis(pause_ms as u64));
    }
}
const MAX_LINE_BYTES: usize = 8 * 1024 * 1024;
const MAX_DELIMITED_RECORD_BYTES: usize = 8 * 1024 * 1024;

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
    if cancel.load(Ordering::Relaxed) {
        return Err(anyhow!("import cancelled by user"));
    }
    let path_text = path.to_string_lossy().to_string();
    let bytes_total = std::fs::metadata(path).map(|m|m.len()).unwrap_or(0);
    // Validate the container and its schema before the expensive full-file
    // fingerprint pass. This makes a wrong/malformed Blockchair archive fail
    // immediately instead of appearing stuck while hashing tens of gigabytes.
    if let Ok(mut state) = progress.lock() {
        state.bytes_total = bytes_total;
        state.bytes_read = 0;
        state.message = "Быстрая проверка формата и структуры…".into();
    }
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
        return Err(anyhow!("BIN format is not verified; arbitrary 20-byte chunks are not imported"));
    } else if logical_name.ends_with(".hex") {
        Format::HexLines
    } else if logical_name.ends_with(".txt") {
        Format::Text
    } else {
        return Err(anyhow!("unsupported file extension; expected CSV, TSV, JSONL, TXT, HEX, or BIN (optionally GZIP)"));
    };
    // Reject metadata-only CSV/TSV before registering a source. The validation
    // reader is reopened independently so the actual parser still starts at byte zero.
    if let Format::Delimited(delimiter) = format {
        validate_delimited_header(path, delimiter)?;
    }

    // Only after a cheap format/schema preflight do we read the whole archive
    // for a stable fingerprint. Progress is explicit during this unavoidable
    // streaming pass; completed unchanged sources are reused without reindexing.
    if let Ok(mut state) = progress.lock() {
        state.bytes_read = 0;
        state.message = "Структура подтверждена · вычисление SHA-256…".into();
    }
    let fingerprint = fingerprint_file(path, &progress, &cancel)?;
    if let Some((source_id, record_count)) = db.completed_source_for_path_fingerprint(path, &fingerprint)? {
        let stats = ImportStats {
            source_id, records_read: record_count, records_inserted: 0,
            duplicates: 0, errors: 0, bytes_read: bytes_total, bytes_total,
            finished: true,
            message: "Файл не изменился · готовый индекс использован повторно".into(),
        };
        if let Ok(mut state) = progress.lock() { *state = stats.clone(); }
        return Ok(stats);
    }
    if let Ok(mut state) = progress.lock() {
        state.bytes_read = 0;
        state.message = "Хеш готов · начинается чтение данных".into();
    }
    let source_id = db.create_source_fingerprinted(source_name, &path_text, Some(&fingerprint))?;
    db.set_source_status(source_id, "running")?;
    let mut stats = ImportStats { source_id, bytes_total, message: "Import running".into(), ..Default::default() };
    publish_progress(&stats, &progress, &byte_counter);
    let import_result = thread::scope(|scope| -> Result<()> {
        let (tx, rx) = bounded::<DbMessage>(QUEUE_BATCHES.load(Ordering::Relaxed));
        let writer_progress = Arc::clone(&progress);
        let db_writer = &mut *db;
        let writer = scope.spawn(move || -> Result<(u64, u64)> {
            let mut inserted_total = 0u64;
            let mut duplicate_total = 0u64;
            let mut write_error = None;
            // Drain the bounded queue even after a database error. Returning
            // early would disconnect the receiver and could strand the parser
            // while it is blocked on a full bounded channel.
            while let Ok(message) = rx.recv() {
                if write_error.is_some() { continue; }
                let result = match message {
                    DbMessage::Batch(rows) => {
                        match db_writer.available_data_space() {
                            Ok(free) if free >= MIN_FREE_SPACE_BYTES.load(Ordering::Relaxed) => {
                                db_writer.insert_batch(source_id, &rows).map(|(inserted, duplicates)| {
                                    inserted_total += inserted;
                                    duplicate_total += duplicates;
                                    if let Ok(mut current) = writer_progress.lock() {
                                        current.records_inserted += inserted;
                                        current.duplicates += duplicates;
                                    }
                                })
                            }
                            Ok(free) => Err(anyhow!(
                                "continuous disk guard stopped import: only {} MiB remain; at least {} MiB required",
                                free / 1024 / 1024,
                                MIN_FREE_SPACE_BYTES.load(Ordering::Relaxed) / 1024 / 1024
                            )),
                            Err(error) => Err(error),
                        }
                    },
                    DbMessage::Error(record_no, message) => db_writer.add_error(source_id, record_no, &message),
                };
                if let Err(error) = result { write_error = Some(error); }
            }
            if let Some(error) = write_error { return Err(error); }
            Ok((inserted_total, duplicate_total))
        });
        let parsed = match format {
            Format::Delimited(delim) => import_delimited(&tx, source_id, chained, delim, &mut stats, &progress, &byte_counter, &cancel),
            Format::Jsonl => import_jsonl(&tx, source_id, chained, &mut stats, &progress, &byte_counter, &cancel),
            Format::HexLines | Format::Text => import_lines(&tx, source_id, chained, format, &mut stats, &progress, &byte_counter, &cancel),
        };
        drop(tx);
        let written = writer.join().map_err(|_| anyhow!("SQLite writer thread panicked"))??;
        stats.records_inserted += written.0;
        stats.duplicates += written.1;
        parsed
    });
    if let Err(error) = import_result {
        // Keep committed batches so the same fingerprint can be replayed
        // idempotently after cancellation, a disk-space guard, or an I/O error.
        // The next import starts at byte zero; the unique source/value index
        // prevents duplicates while allowing the missing tail to be inserted.
        let status = if cancel.load(Ordering::Relaxed) { "paused" } else { "failed" };
        db.set_source_status(source_id, status)?;
        stats.bytes_read = byte_counter.load(Ordering::Relaxed);
        stats.finished = true;
        stats.message = format!("Import {status}; committed batches were preserved: {error}");
        publish_progress(&stats, &progress, &byte_counter);
        return Err(error);
    }
    stats.bytes_read = byte_counter.load(Ordering::Relaxed);
    publish_progress(&stats, &progress, &byte_counter);
    // Index maintenance is best-effort after the data transaction has
    // completed. It must not turn a committed import into a reported failure.
    let optimize_warning = db.optimize().err().map(|error| error.to_string());
    db.set_source_status(source_id, "completed")?;
    stats.finished = true;
    stats.message = match optimize_warning {
        Some(warning) => format!("Import complete; SQLite optimize warning: {warning}"),
        None => "Import complete".into(),
    };
    publish_progress(&stats, &progress, &byte_counter);
    Ok(stats)
}

fn validate_delimited_header(path: &Path, delimiter: u8) -> Result<()> {
    let file = File::open(path).with_context(|| format!("open {} for CSV header validation", path.display()))?;
    let mut probe = BufReader::new(file);
    let is_gzip = probe.fill_buf()?.starts_with(&[0x1f, 0x8b]);
    let reader: Box<dyn Read> = if is_gzip {
        Box::new(MultiGzDecoder::new(probe))
    } else {
        Box::new(probe)
    };
    let bounded = CsvRecordLimitReader::new(reader, delimiter, MAX_DELIMITED_RECORD_BYTES);
    let mut csv = csv::ReaderBuilder::new().delimiter(delimiter).from_reader(bounded);
    let headers = csv.headers()?.clone();
    let has_address_field = headers.iter().any(|header| {
        ADDRESS_FIELDS.contains(
            &header.trim_start_matches('\u{feff}').trim().to_ascii_lowercase().as_str()
        )
    });
    if !has_address_field {
        anyhow::bail!("no searchable address columns found; expected address/legacy/legacy_uncompressed/nested_segwit/native_segwit");
    }
    Ok(())
}

fn fingerprint_file(
    path: &Path,
    progress: &Arc<Mutex<ImportStats>>,
    cancel: &Arc<AtomicBool>,
) -> Result<String> {
    let mut file = File::open(path).with_context(|| format!("open {} for fingerprint", path.display()))?;
    let mut hasher = Sha256::new();
    let mut buffer = vec![0u8; 1024 * 1024];
    let mut bytes_read = 0u64;
    loop {
        if cancel.load(Ordering::Relaxed) {
            anyhow::bail!("import cancelled by user during source fingerprinting");
        }
        let read = file.read(&mut buffer)?;
        if read == 0 { break; }
        hasher.update(&buffer[..read]);
        bytes_read += read as u64;
        if let Ok(mut state) = progress.lock() {
            state.bytes_read = bytes_read;
            state.message = format!("Подготовка источника · SHA-256 · {:.1}%", if state.bytes_total > 0 { bytes_read as f64 * 100.0 / state.bytes_total as f64 } else { 0.0 });
        }
    }
    Ok(format!("{:x}", hasher.finalize()))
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
    if let Ok(mut current)=progress.lock(){
        snapshot.records_inserted=current.records_inserted;
        snapshot.duplicates=current.duplicates;
        *current=snapshot;
    }
}

#[derive(Clone, Copy)]
enum Format { Delimited(u8), Jsonl, HexLines, Text }

type ImportRow = (String, String, u64, String);
enum DbMessage { Batch(Vec<ImportRow>), Error(u64, String) }
fn send_error(sender: &Sender<DbMessage>, record_no: u64, message: impl Into<String>) -> Result<()> {
    sender.send(DbMessage::Error(record_no, message.into())).map_err(|_| anyhow!("SQLite writer stopped"))
}
fn push_row(sender:&Sender<DbMessage>, batch:&mut Vec<ImportRow>) -> Result<()> {
    if batch.len() >= batch_size() {
        sender.send(DbMessage::Batch(std::mem::take(batch))).map_err(|_| anyhow!("SQLite writer stopped"))?;
        *batch = Vec::with_capacity(batch_size());
    }
    Ok(())
}
fn flush(sender:&Sender<DbMessage>, batch:&mut Vec<ImportRow>)->Result<()> {
    if !batch.is_empty() {
        sender.send(DbMessage::Batch(std::mem::take(batch))).map_err(|_| anyhow!("SQLite writer stopped"))?;
    }
    Ok(())
}
fn add_values(sender:&Sender<DbMessage>, batch:&mut Vec<ImportRow>, stats:&mut ImportStats,
              raw:&str, no:u64, field:&str)->Result<()> {
    let normalized = if field.starts_with("opaque20_") {
        normalize_opaque20_hex(raw)
    } else {
        normalize_address(raw)
    };
    if let Some(v) = normalized {
        batch.push((v, raw.trim().to_string(), no, field.to_string()));
        push_row(sender, batch)?;
    } else if field == "text" {
        stats.errors += 1;
        send_error(sender,no,"invalid Bitcoin address checksum or format")?;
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

#[allow(clippy::too_many_arguments)]
fn import_lines<R:Read>(sender:&Sender<DbMessage>,_source:i64,reader:R,fmt:Format,stats:&mut ImportStats,progress:&Arc<Mutex<ImportStats>>,bytes:&Arc<AtomicU64>,cancel:&Arc<AtomicBool>)->Result<()> {
    let mut reader=BufReader::with_capacity(1024*1024,reader);
    let mut line=Vec::with_capacity(4096);
    let mut batch=Vec::with_capacity(batch_size());
    let mut no=0u64;
    loop {
        if cancel.load(Ordering::Relaxed) { return Err(anyhow!("import cancelled by user")); }
        let Some(valid_line)=read_bounded_line(&mut reader,&mut line)? else {break};
        no+=1;
        if no.is_multiple_of(4096) { publish_progress(stats,progress,bytes); }
        throttle_parser(no);
        if !valid_line {
            stats.records_read += 1;
            stats.errors += 1;
            send_error(sender,no,"line exceeds 8 MiB")?;
            continue;
        }
        let s=match std::str::from_utf8(&line) {
            Ok(value) => value,
            Err(_) => {
                stats.records_read += 1;
                stats.errors += 1;
                send_error(sender,no,"invalid UTF-8; expected ASCII-compatible text")?;
                continue;
            }
        };
        let value=s.trim();
        let value=if no==1 { value.strip_prefix('\u{feff}').unwrap_or(value) } else { value };
        if value.is_empty(){continue}
        stats.records_read += 1;
        match fmt {
            Format::HexLines => {
                if normalize_opaque20_hex(value).is_some() {
                    add_values(sender,&mut batch,stats,value,no,"opaque20_hex")?;
                } else { stats.errors+=1; send_error(sender,no,"expected exactly 40 hexadecimal characters")?; }
            },
            _ => add_values(sender,&mut batch,stats,value,no,"text")?,
        }
    }
    flush(sender,&mut batch)?;
    publish_progress(stats,progress,bytes);
    Ok(())
}
fn import_jsonl<R:Read>(sender:&Sender<DbMessage>,_source:i64,reader:R,stats:&mut ImportStats,progress:&Arc<Mutex<ImportStats>>,bytes:&Arc<AtomicU64>,cancel:&Arc<AtomicBool>)->Result<()> {
    let mut reader=BufReader::with_capacity(1024*1024,reader);
    let mut line=Vec::new();
    let mut batch=Vec::with_capacity(batch_size());
    let mut no=0u64;
    loop {
        if cancel.load(Ordering::Relaxed) { return Err(anyhow!("import cancelled by user")); }
        let Some(valid_line)=read_bounded_line(&mut reader,&mut line)? else {break};
        no+=1;
        if no.is_multiple_of(4096) { publish_progress(stats,progress,bytes); }
        throttle_parser(no);
        if !valid_line {
            stats.records_read += 1;
            stats.errors += 1;
            send_error(sender,no,"JSONL line exceeds 8 MiB")?;
            continue;
        }
        let json_line = if no == 1 { line.strip_prefix(&[0xEF,0xBB,0xBF]).unwrap_or(&line) } else { &line };
        if json_line.iter().all(|b|b.is_ascii_whitespace()){continue}
        stats.records_read += 1;
        let parsed:serde_json::Value=match serde_json::from_slice(json_line){
            Ok(v)=>v,Err(e)=>{stats.errors+=1;send_error(sender,no,format!("invalid JSON: {e}"))?;continue}
        };
        let mut found=false;
        if let Some(obj)=parsed.as_object(){
            for field in ADDRESS_FIELDS {
                if let Some(v)=obj.get(*field).and_then(|v|v.as_str()){
                    found=true;
                    if let Some(norm)=normalize_address(v) {
                        batch.push((norm,v.trim().to_string(),no,(*field).to_string()));
                        push_row(sender,&mut batch)?;
                    } else if !v.trim().is_empty() {
                        stats.errors+=1;
                        send_error(sender,no,format!("invalid Bitcoin address in field {field}"))?;
                    }
                }
            }
        }
        if !found { stats.errors+=1; send_error(sender,no,"no supported address fields in JSON object")?; }
    }
    flush(sender,&mut batch)?;
    publish_progress(stats,progress,bytes);
    Ok(())
}
struct CsvRecordLimitReader<R> {
    inner: R,
    delimiter: u8,
    max_record_bytes: usize,
    record_bytes: usize,
    in_quotes: bool,
    pending_quote: bool,
    field_start: bool,
}

impl<R> CsvRecordLimitReader<R> {
    fn new(inner: R, delimiter: u8, max_record_bytes: usize) -> Self {
        Self {
            inner,
            delimiter,
            max_record_bytes,
            record_bytes: 0,
            in_quotes: false,
            pending_quote: false,
            field_start: true,
        }
    }
}

impl<R: Read> Read for CsvRecordLimitReader<R> {
    fn read(&mut self, buffer: &mut [u8]) -> std::io::Result<usize> {
        let read = self.inner.read(buffer)?;
        for byte in &buffer[..read] {
            self.record_bytes += 1;
            if self.record_bytes > self.max_record_bytes {
                return Err(std::io::Error::new(
                    std::io::ErrorKind::InvalidData,
                    format!("CSV record exceeds {} MiB", self.max_record_bytes / 1024 / 1024),
                ));
            }
            if self.in_quotes {
                if self.pending_quote {
                    if *byte == b'"' {
                        self.pending_quote = false;
                        continue;
                    }
                    self.in_quotes = false;
                    self.pending_quote = false;
                } else if *byte == b'"' {
                    self.pending_quote = true;
                    continue;
                } else {
                    continue;
                }
            }
            if self.field_start && *byte == b'"' {
                self.in_quotes = true;
                self.field_start = false;
            } else if *byte == self.delimiter {
                self.field_start = true;
            } else if *byte == b'\n' {
                self.record_bytes = 0;
                self.field_start = true;
            } else {
                self.field_start = false;
            }
        }
        Ok(read)
    }
}

#[allow(clippy::too_many_arguments)]
fn import_delimited<R:Read>(sender:&Sender<DbMessage>,_source:i64,reader:R,delimiter:u8,stats:&mut ImportStats,progress:&Arc<Mutex<ImportStats>>,bytes:&Arc<AtomicU64>,cancel:&Arc<AtomicBool>)->Result<()> {
    let bounded_reader = CsvRecordLimitReader::new(reader, delimiter, MAX_DELIMITED_RECORD_BYTES);
    let mut rdr = csv::ReaderBuilder::new().delimiter(delimiter).from_reader(bounded_reader);
    let headers=rdr.headers()?.clone();
    let indexes:Vec<(usize,String)>=headers.iter().enumerate()
        .filter(|(_,h)|ADDRESS_FIELDS.contains(&h.trim_start_matches('\u{feff}').trim().to_ascii_lowercase().as_str()))
        .map(|(i,h)|(i,h.to_string())).collect();
    if indexes.is_empty() {
        return Err(anyhow!("no searchable address columns found; expected address/legacy/legacy_uncompressed/nested_segwit/native_segwit"));
    }
    let mut batch=Vec::with_capacity(batch_size());
    for (idx,row) in rdr.records().enumerate(){
        if cancel.load(Ordering::Relaxed) { return Err(anyhow!("import cancelled by user")); }
        let no=idx as u64+1;
        if no.is_multiple_of(4096) { publish_progress(stats,progress,bytes); }
        throttle_parser(no);
        stats.records_read += 1;
        match row {
            Ok(record)=>{
                for (i,field) in &indexes {
                    if let Some(v)=record.get(*i) {
                        if let Some(norm)=normalize_address(v){
                            batch.push((norm,v.trim().to_string(),no,field.clone()));
                            push_row(sender,&mut batch)?;
                        } else if !v.trim().is_empty() {
                            stats.errors+=1;
                            send_error(sender,no,format!("invalid Bitcoin address in field {field}"))?;
                        }
                    }
                }
            },
            Err(e)=>{stats.errors+=1;send_error(sender,no,e.to_string())?;}
        }
    }
    flush(sender,&mut batch)?;
    publish_progress(stats,progress,bytes);
    Ok(())
}


#[cfg(test)]
mod bounded_reader_tests {
    use super::*;
    use std::io::Write;

    #[test]
    fn blockchair_gzip_tsv_imports_address_column() {
        use flate2::{write::GzEncoder, Compression};

        let dir = tempfile::tempdir().unwrap();
        let input = dir.path().join("blockchair_bitcoin_addresses_latest.tsv.gz");
        let file = std::fs::File::create(&input).unwrap();
        let mut gzip = GzEncoder::new(file, Compression::fast());
        gzip.write_all(
            b"address\tbalance\n1BoatSLRHtKNngkdXEeobR76b53LETtpyT\t0\n",
        ).unwrap();
        gzip.finish().unwrap();

        let mut db = Database::open(&dir.path().join("snapshot.sqlite")).unwrap();
        let stats = import_file(&mut db, &input, "Blockchair fixture").unwrap();

        assert_eq!(stats.records_read, 1);
        assert_eq!(stats.records_inserted, 1);
        assert_eq!(stats.errors, 0);
        assert_eq!(db.sources().unwrap()[0].record_count, 1);
    }

    #[test]
    fn blockchair_wrong_header_fails_before_fingerprinting_or_source_creation() {
        use flate2::{write::GzEncoder, Compression};

        let dir = tempfile::tempdir().unwrap();
        let input = dir.path().join("blockchair_bitcoin_addresses_latest.tsv.gz");
        let file = std::fs::File::create(&input).unwrap();
        let mut gzip = GzEncoder::new(file, Compression::fast());
        gzip.write_all(b"wallet\tbalance\nnot-an-address\t0\n").unwrap();
        gzip.finish().unwrap();

        let mut db = Database::open(&dir.path().join("snapshot.sqlite")).unwrap();
        let error = import_file(&mut db, &input, "Invalid Blockchair fixture").unwrap_err();

        assert!(error.to_string().contains("no searchable address columns"));
        assert!(db.sources().unwrap().is_empty());
    }

    #[test]
    fn cancelled_import_before_start_does_not_register_source() {
        let dir = tempfile::tempdir().unwrap();
        let input = dir.path().join("addresses.txt");
        std::fs::write(&input, "1BoatSLRHtKNngkdXEeobR76b53LETtpyT\\n").unwrap();
        let mut db = Database::open(&dir.path().join("snapshot.sqlite")).unwrap();

        let cancel = Arc::new(AtomicBool::new(true));
        let result = import_file_with_progress(
            &mut db,
            &input,
            "fixture",
            Arc::new(Mutex::new(ImportStats::default())),
            cancel,
        );
        assert!(result.is_err());
        assert!(db.sources().unwrap().is_empty());
    }

    #[test]
    fn txt_import_accepts_segwit_addresses() {
        let dir = tempfile::tempdir().unwrap();
        let input = dir.path().join("segwit.txt");
        std::fs::write(&input, "bc1qw508d6qejxtdg4y5r3zarvary0c5xw7kv8f3t4\n").unwrap();
        let mut db = Database::open(&dir.path().join("snapshot.sqlite")).unwrap();

        let stats = import_file(&mut db, &input, "segwit fixture").unwrap();

        assert_eq!(stats.records_inserted, 1);
        assert_eq!(db.sources().unwrap()[0].record_count, 1);
    }

    #[test]
    fn replaying_paused_import_keeps_existing_rows_and_adds_missing_rows() {
        let dir = tempfile::tempdir().unwrap();
        let input = dir.path().join("resume.txt");
        let first = "1BoatSLRHtKNngkdXEeobR76b53LETtpyT";
        let second = "3J98t1WpEZ73CNmQviecrnyiWrnqRhWNLy";
        std::fs::write(&input, format!("{first}\n{second}\n")).unwrap();
        let mut db = Database::open(&dir.path().join("snapshot.sqlite")).unwrap();

        let progress = Arc::new(Mutex::new(ImportStats::default()));
        let cancel = Arc::new(AtomicBool::new(false));
        let fingerprint = fingerprint_file(&input, &progress, &cancel).unwrap();
        let path = std::fs::canonicalize(&input).unwrap().display().to_string();
        let source_id = db.create_source_fingerprinted("resume fixture", &path, Some(&fingerprint)).unwrap();
        db.add_one_for_test(source_id, first, 1).unwrap();
        db.set_source_status(source_id, "paused").unwrap();

        let stats = import_file(&mut db, &input, "resume fixture").unwrap();

        assert_eq!(db.sources().unwrap()[0].record_count, 2);
        assert_eq!(stats.records_inserted, 1);
        assert_eq!(stats.duplicates, 1);
    }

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
