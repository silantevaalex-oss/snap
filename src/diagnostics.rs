use anyhow::{Context, Result};
use flate2::read::MultiGzDecoder;
use std::{fs::File, io::{BufRead, BufReader, Read}, path::Path};

const SAMPLE_LIMIT: usize = 8 * 1024 * 1024;

#[derive(Debug, Clone, Default)]
pub struct FileDiagnostic {
    pub path: String,
    pub physical_bytes: u64,
    pub gzip: bool,
    pub detected_format: String,
    pub confidence: String,
    pub sample_truncated: bool,
    pub utf8_valid: bool,
    pub delimiter: String,
    pub headers: Vec<String>,
    pub sample_rows: usize,
    pub valid_address_samples: usize,
    pub opaque20_samples: usize,
    pub invalid_samples: usize,
    pub notes: Vec<String>,
}

pub fn inspect_file(path: &Path) -> Result<FileDiagnostic> {
    let canonical_path = std::fs::canonicalize(path)
        .with_context(|| format!("resolve {}", path.display()))?;
    let path = canonical_path.as_path();
    let metadata = std::fs::metadata(path).with_context(|| format!("stat {}", path.display()))?;
    let file = File::open(path).with_context(|| format!("open {}", path.display()))?;
    let mut probe = BufReader::new(file);
    let gzip = probe.fill_buf()?.starts_with(&[0x1f, 0x8b]);
    let file_name = path.file_name().and_then(|s|s.to_str()).unwrap_or("").to_ascii_lowercase();
    if file_name.ends_with(".gz") && !gzip {
        return Err(anyhow::anyhow!("file has .gz extension but GZIP signature is missing"));
    }
    let reader: Box<dyn Read> = if gzip { Box::new(MultiGzDecoder::new(probe)) } else { Box::new(probe) };
    let mut sample = Vec::with_capacity(SAMPLE_LIMIT);
    reader.take((SAMPLE_LIMIT + 1) as u64).read_to_end(&mut sample)?;
    let truncated = sample.len() > SAMPLE_LIMIT;
    sample.truncate(SAMPLE_LIMIT);
    // Do not classify a partial trailing line as a malformed record.
    if truncated {
        if let Some(last_newline) = sample.iter().rposition(|byte| *byte == b'\n') {
            sample.truncate(last_newline + 1);
        } else {
            sample.clear();
        }
    }
    let utf8_valid = std::str::from_utf8(&sample).is_ok();
    let text = String::from_utf8_lossy(&sample);
    let lower = file_name.strip_suffix(".gz").unwrap_or(&file_name).to_owned();
    let mut result = FileDiagnostic {
        path: path.display().to_string(),
        physical_bytes: metadata.len(),
        gzip,
        detected_format: "Не определён".into(),
        confidence: "Низкая".into(),
        sample_truncated: truncated,
        utf8_valid,
        ..Default::default()
    };
    if truncated { result.notes.push("Проба ограничена 8 MiB; статистика относится только к образцу".into()); }
    if !utf8_valid { result.notes.push("В образце обнаружены некорректные UTF-8 байты; текстовая статистика может быть неполной".into()); }
    if gzip { result.notes.push("GZIP-сигнатура подтверждена; проверена только начальная часть потока".into()); }
    if lower.ends_with(".jsonl") || lower.ends_with(".ndjson") {
        result.detected_format = "JSONL-кандидат".into();
        for line in text.lines().take(200) {
            let line = line.strip_prefix('\u{feff}').unwrap_or(line);
            if line.trim().is_empty() { continue; }
            result.sample_rows += 1;
            match serde_json::from_str::<serde_json::Value>(line) {
                Ok(v) => {
                    let mut found = false;
                    if let Some(obj) = v.as_object() {
                        for key in ["address","legacy","legacy_uncompressed","nested_segwit","native_segwit"] {
                            if let Some(s) = obj.get(key).and_then(|x|x.as_str()) {
                                found = true;
                                if crate::normalize::normalize_address(s).is_some() { result.valid_address_samples += 1; }
                                else { result.invalid_samples += 1; }
                            }
                        }
                    }
                    if !found { result.invalid_samples += 1; }
                }
                Err(_) => result.invalid_samples += 1,
            }
        }
        result.confidence = if result.valid_address_samples > 0 && result.invalid_samples == 0 { "Высокая".into() } else if result.sample_rows > 0 { "Средняя".into() } else { "Низкая".into() };
        result.notes.push("JSONL распознан по структуре образца; приватные ключи и metadata не индексируются".into());
    } else if lower.ends_with(".csv") || lower.ends_with(".tsv") {
        let delimiter = if lower.ends_with(".tsv") { b'\t' } else { b',' };
        result.delimiter = if delimiter == b'\t' { "TAB".into() } else { "comma".into() };
        result.detected_format = if delimiter == b'\t' { "TSV-кандидат".into() } else { "CSV-кандидат".into() };
        let mut csv = csv::ReaderBuilder::new().delimiter(delimiter).from_reader(text.as_bytes());
        if let Ok(headers) = csv.headers() {
            result.headers = headers.iter().map(str::to_owned).collect();
            let indexes: Vec<usize> = result.headers.iter().enumerate()
                .filter(|(_,h)| ["address","legacy","legacy_uncompressed","nested_segwit","native_segwit"].contains(&h.trim_start_matches('\u{feff}').trim().to_ascii_lowercase().as_str()))
                .map(|(i,_)|i).collect();
            for row in csv.records().take(200) {
                result.sample_rows += 1;
                match row {
                    Ok(row) => {
                        for idx in &indexes {
                            if let Some(value) = row.get(*idx) {
                                if crate::normalize::normalize_address(value).is_some() { result.valid_address_samples += 1; }
                                else if !value.trim().is_empty() { result.invalid_samples += 1; }
                            }
                        }
                    }
                    Err(_) => result.invalid_samples += 1,
                }
            }
        }
        result.confidence = if !result.headers.is_empty() && result.valid_address_samples > 0 && result.invalid_samples == 0 { "Высокая".into() } else if !result.headers.is_empty() { "Средняя".into() } else { "Низкая".into() };
        if result.headers.is_empty() { result.notes.push("Не удалось прочитать заголовки".into()); }
        if !result.headers.iter().any(|h| ["address","legacy","legacy_uncompressed","nested_segwit","native_segwit"].contains(&h.trim().to_ascii_lowercase().as_str())) {
            result.notes.push("Не найдены разрешённые адресные столбцы; импорт должен быть отклонён".into());
        }
    } else if lower.ends_with(".hex") {
        result.detected_format = "HEX-кандидат (opaque20)".into();
        for (index,line) in text.lines().take(200).enumerate() {
            let value = line.trim();
            let value = if index == 0 { value.strip_prefix('\u{feff}').unwrap_or(value) } else { value };
            if value.is_empty() { continue; }
            result.sample_rows += 1;
            if crate::normalize::normalize_opaque20_hex(value).is_some() { result.opaque20_samples += 1; }
            else { result.invalid_samples += 1; }
        }
        result.confidence = if result.sample_rows > 0 && result.invalid_samples == 0 { "Высокая".into() } else if result.opaque20_samples > 0 { "Средняя".into() } else { "Низкая".into() };
        result.notes.push("40 hex-символов классифицируются только как opaque20, не как HASH160".into());
    } else if lower.ends_with(".bin") {
        result.detected_format = "BIN неизвестной структуры".into();
        result.confidence = "Недостаточно данных".into();
        result.notes.push("Диагностика не подтверждает структуру записей; импорт заблокирован".into());
    } else if lower.ends_with(".blf") {
        result.detected_format = "BLF неизвестной структуры".into();
        result.confidence = "Недостаточно данных".into();
        result.notes.push("Парсер BLF не реализован; импорт заблокирован".into());
    } else if lower.ends_with(".txt") {
        result.detected_format = "TXT / Bitcoin address-кандидат".into();
        for (index,line) in text.lines().take(200).enumerate() {
            let value = line.trim();
            let value = if index == 0 { value.strip_prefix('\u{feff}').unwrap_or(value) } else { value };
            if value.is_empty() { continue; }
            result.sample_rows += 1;
            if crate::normalize::normalize_address(value).is_some() { result.valid_address_samples += 1; }
            else { result.invalid_samples += 1; }
        }
        result.confidence = if result.sample_rows > 0 && result.invalid_samples == 0 { "Высокая".into() } else if result.valid_address_samples > 0 { "Средняя".into() } else { "Низкая".into() };
        result.notes.push("В TXT принимаются стандартные Bitcoin-адреса с корректной Base58Check или SegWit checksum".into());
    } else {
        result.notes.push("Формат не входит в безопасный список поддерживаемых типов".into());
    }
    Ok(result)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn inspects_blockchair_gzip_tsv_using_address_column() {
        use flate2::{write::GzEncoder, Compression};
        use std::io::Write;

        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("blockchair_bitcoin_addresses_latest.tsv.gz");
        let file = std::fs::File::create(&path).unwrap();
        let mut gzip = GzEncoder::new(file, Compression::fast());
        gzip.write_all(b"address\\tbalance\\n1BoatSLRHtKNngkdXEeobR76b53LETtpyT\\t0\\n").unwrap();
        gzip.finish().unwrap();

        let report = inspect_file(&path).unwrap();
        assert!(report.gzip);
        assert_eq!(report.detected_format, "TSV-кандидат");
        assert_eq!(report.valid_address_samples, 1);
        assert_eq!(report.invalid_samples, 0);
        assert!(report.headers.iter().any(|header| header == "address"));
    }

    #[test]
    fn blockchair_wrong_tsv_header_is_not_reported_as_importable() {
        use flate2::{write::GzEncoder, Compression};
        use std::io::Write;

        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("blockchair_bitcoin_addresses_latest.tsv.gz");
        let file = std::fs::File::create(&path).unwrap();
        let mut gzip = GzEncoder::new(file, Compression::fast());
        gzip.write_all(b"wallet\\tbalance\\nnot-an-address\\t0\\n").unwrap();
        gzip.finish().unwrap();

        let report = inspect_file(&path).unwrap();
        assert_eq!(report.detected_format, "TSV-кандидат");
        assert_eq!(report.valid_address_samples, 0);
        assert!(report.notes.iter().any(|note| note.contains("адресные столбцы")));
    }

    #[test]
    fn inspects_jsonl_and_reports_valid_address_fields() {
        let dir=tempfile::tempdir().unwrap();
        let path=dir.path().join("sample.jsonl");
        std::fs::write(&path, "{\"address\":\"1BoatSLRHtKNngkdXEeobR76b53LETtpyT\",\"value\":\"metadata\"}\n").unwrap();
        let d=inspect_file(&path).unwrap();
        assert_eq!(d.valid_address_samples,1);
        assert_eq!(d.detected_format,"JSONL-кандидат");
    }
    #[test]
    fn rejects_gzip_extension_without_gzip_signature() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("not-gzip.jsonl.gz");
        std::fs::write(&path, "{\"address\":\"1BoatSLRHtKNngkdXEeobR76b53LETtpyT\"}\n").unwrap();
        assert!(inspect_file(&path).unwrap_err().to_string().contains("GZIP signature is missing"));
    }

    #[test]
    fn tsv_extension_controls_diagnostic_delimiter() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("sample.tsv");
        std::fs::write(&path, "address,description\n1BoatSLRHtKNngkdXEeobR76b53LETtpyT,example\n").unwrap();
        let report = inspect_file(&path).unwrap();
        assert_eq!(report.delimiter, "TAB");
        assert_eq!(report.headers.len(), 1);
    }

    #[test]
    fn does_not_infer_importer_format_from_content_when_extension_is_unknown() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("addresses.payload");
        std::fs::write(&path, "{\"address\":\"1BoatSLRHtKNngkdXEeobR76b53LETtpyT\"}\n").unwrap();
        let report = inspect_file(&path).unwrap();
        assert_eq!(report.detected_format, "Не определён");
        assert_eq!(report.valid_address_samples, 0);
    }

    #[test]
    fn txt_extension_is_not_misclassified_as_jsonl_by_content() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("addresses.txt");
        std::fs::write(&path, "{\"address\":\"1BoatSLRHtKNngkdXEeobR76b53LETtpyT\"}\n").unwrap();
        let report = inspect_file(&path).unwrap();
        assert!(report.detected_format.starts_with("TXT"));
        assert_eq!(report.valid_address_samples, 0);
    }

    #[test]
    fn txt_accepts_segwit_addresses() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("segwit.txt");
        std::fs::write(&path, "bc1qw508d6qejxtdg4y5r3zarvary0c5xw7kv8f3t4\n").unwrap();
        let report = inspect_file(&path).unwrap();
        assert_eq!(report.valid_address_samples, 1);
        assert_eq!(report.invalid_samples, 0);
    }

    #[test]
    fn reports_invalid_utf8_in_diagnostic_sample() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("bad-encoding.txt");
        std::fs::write(&path, [0xff, b'\n']).unwrap();
        let report = inspect_file(&path).unwrap();
        assert!(!report.utf8_valid);
        assert!(report.notes.iter().any(|note| note.contains("UTF-8")));
    }

}
