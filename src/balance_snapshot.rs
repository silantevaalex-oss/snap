use anyhow::{anyhow, Context, Result};
use flate2::read::MultiGzDecoder;
use serde_json::Value;
use std::{
    collections::{HashMap, HashSet},
    fs::File,
    io::{BufRead, BufReader},
    path::Path,
};

const ADDRESS_FIELDS: &[&str] = &[
    "address", "legacy", "legacy_uncompressed", "nested_segwit", "native_segwit",
];

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct BalanceReport {
    pub input_records: u64,
    pub candidate_addresses: u64,
    pub matched_addresses: u64,
    pub nonzero_addresses: u64,
    pub zero_addresses: u64,
    pub missing_addresses: u64,
    pub invalid_records: u64,
    pub total_satoshis: u128,
}

/// Compare addresses from JSONL records with a Blockchair address TSV snapshot.
/// The candidate set is held in memory; the potentially huge snapshot is streamed once.
pub fn check_jsonl_against_blockchair(
    jsonl_path: &Path,
    snapshot_path: &Path,
    output_csv: &Path,
) -> Result<BalanceReport> {
    let mut candidates: HashMap<String, Vec<(u64, String, String)>> = HashMap::new();
    let input = BufReader::new(File::open(jsonl_path)
        .with_context(|| format!("open JSONL {}", jsonl_path.display()))?);
    let mut report = BalanceReport::default();

    for (index, line) in input.lines().enumerate() {
        let line_no = index as u64 + 1;
        let line = line.with_context(|| format!("read JSONL line {line_no}"))?;
        if line.trim().is_empty() { continue; }
        report.input_records += 1;
        let value: Value = match serde_json::from_str(&line) {
            Ok(value) => value,
            Err(_) => { report.invalid_records += 1; continue; }
        };
        let Some(object) = value.as_object() else {
            report.invalid_records += 1;
            continue;
        };
        let local_id = object.get("local_id").map(value_as_string).unwrap_or_default();
        for field in ADDRESS_FIELDS {
            if let Some(raw) = object.get(*field).and_then(Value::as_str) {
                let address = raw.trim();
                if !address.is_empty() {
                    candidates.entry(address.to_owned()).or_default()
                        .push((line_no, local_id.clone(), (*field).to_owned()));
                }
            }
        }
        // Some Puzzle Lab exports store the primary address only as "value".
        // Accept it only when it looks like a Bitcoin address; never inspect private-key fields.
        if let Some(raw) = object.get("value").and_then(Value::as_str) {
            let address = raw.trim();
            if looks_like_bitcoin_address(address) {
                candidates.entry(address.to_owned()).or_default()
                    .push((line_no, local_id, "value".to_owned()));
            }
        }
    }
    report.candidate_addresses = candidates.len() as u64;
    if candidates.is_empty() {
        anyhow::bail!("JSONL не содержит адресов в поддерживаемых полях");
    }

    let file = File::open(snapshot_path)
        .with_context(|| format!("open Blockchair snapshot {}", snapshot_path.display()))?;
    let reader: Box<dyn std::io::Read> = if snapshot_path.extension()
        .and_then(|v| v.to_str()).is_some_and(|v| v.eq_ignore_ascii_case("gz")) {
        Box::new(MultiGzDecoder::new(file))
    } else {
        Box::new(file)
    };
    let mut tsv = csv::ReaderBuilder::new().delimiter(b'\t').flexible(true)
        .from_reader(reader);
    let headers = tsv.headers()?.clone();
    let address_col = headers.iter().position(|h| h.trim().trim_start_matches('\u{feff}').eq_ignore_ascii_case("address"))
        .ok_or_else(|| anyhow!("Blockchair TSV: отсутствует столбец address"))?;
    let balance_col = headers.iter().position(|h| h.trim().eq_ignore_ascii_case("balance"))
        .ok_or_else(|| anyhow!("Blockchair TSV: отсутствует столбец balance (ожидаются сатоши)"))?;

    let mut found: HashMap<String, u64> = HashMap::with_capacity(candidates.len());
    for (row_no, row) in tsv.records().enumerate() {
        let row = row.with_context(|| format!("ошибка TSV Blockchair в записи {}", row_no + 2))?;
        let Some(address) = row.get(address_col).map(str::trim).filter(|s| !s.is_empty()) else { continue; };
        if !candidates.contains_key(address) { continue; }
        let raw_balance = row.get(balance_col).unwrap_or("").trim();
        let satoshis: u64 = raw_balance.parse()
            .with_context(|| format!("неверный balance для адреса {address}: {raw_balance}"))?;
        found.insert(address.to_owned(), satoshis);
    }

    let mut writer = csv::Writer::from_path(output_csv)
        .with_context(|| format!("create report {}", output_csv.display()))?;
    writer.write_record(["jsonl_line", "local_id", "address_field", "address", "balance_satoshis", "balance_btc", "snapshot_status"])?;
    let mut unique_found = HashSet::new();
    for (address, origins) in &candidates {
        let balance = found.get(address).copied();
        if let Some(sats) = balance {
            if unique_found.insert(address) {
                report.matched_addresses += 1;
                report.total_satoshis += sats as u128;
                if sats == 0 { report.zero_addresses += 1; } else { report.nonzero_addresses += 1; }
            }
        } else {
            report.missing_addresses += 1;
        }
        for (line_no, local_id, field) in origins {
            let sats = balance.map(|v| v.to_string()).unwrap_or_default();
            let btc = balance.map(|v| format!("{}.{:08}", v / 100_000_000, v % 100_000_000)).unwrap_or_default();
            writer.write_record([
                line_no.to_string(), local_id.clone(), field.clone(), address.clone(), sats, btc,
                if balance.is_some() { "found" } else { "not_in_snapshot" }.to_owned(),
            ])?;
        }
    }
    writer.flush()?;
    Ok(report)
}

fn value_as_string(value: &Value) -> String {
    match value {
        Value::String(s) => s.clone(),
        Value::Number(n) => n.to_string(),
        _ => String::new(),
    }
}

fn looks_like_bitcoin_address(value: &str) -> bool {
    (value.starts_with('1') || value.starts_with('3')) && (26..=35).contains(&value.len())
        || value.to_ascii_lowercase().starts_with("bc1") && (14..=90).contains(&value.len())
}

#[cfg(test)]
mod tests {
    use super::*;
    use flate2::{write::GzEncoder, Compression};
    use std::io::Write;

    #[test]
    fn streams_blockchair_and_reports_satoshis_as_btc() {
        let dir = tempfile::tempdir().unwrap();
        let jsonl = dir.path().join("input.jsonl");
        let snapshot = dir.path().join("blockchair.tsv.gz");
        let output = dir.path().join("balances.csv");
        let address = "1BoatSLRHtKNngkdXEeobR76b53LETtpyT";
        std::fs::write(&jsonl, format!(
            "{{\"local_id\":7,\"address\":\"{address}\"}}\n{{\"local_id\":8,\"legacy\":\"{address}\"}}\n"
        )).unwrap();
        let file = File::create(&snapshot).unwrap();
        let mut gz = GzEncoder::new(file, Compression::default());
        writeln!(gz, "address\tbalance\treceived").unwrap();
        writeln!(gz, "{address}\t123456789\t999").unwrap();
        gz.finish().unwrap();

        let report = check_jsonl_against_blockchair(&jsonl, &snapshot, &output).unwrap();
        assert_eq!(report.input_records, 2);
        assert_eq!(report.candidate_addresses, 1);
        assert_eq!(report.matched_addresses, 1);
        assert_eq!(report.nonzero_addresses, 1);
        assert_eq!(report.total_satoshis, 123456789);
        let csv = std::fs::read_to_string(output).unwrap();
        assert!(csv.contains("1.23456789"));
    }

    #[test]
    fn rejects_snapshot_without_balance_column() {
        let dir = tempfile::tempdir().unwrap();
        let jsonl = dir.path().join("input.jsonl");
        let snapshot = dir.path().join("bad.tsv");
        let output = dir.path().join("out.csv");
        std::fs::write(&jsonl, "{\"address\":\"1BoatSLRHtKNngkdXEeobR76b53LETtpyT\"}\n").unwrap();
        std::fs::write(&snapshot, "address\treceived\n1BoatSLRHtKNngkdXEeobR76b53LETtpyT\t5\n").unwrap();
        let error = check_jsonl_against_blockchair(&jsonl, &snapshot, &output).unwrap_err();
        assert!(error.to_string().contains("balance"));
    }
}
