use anyhow::{Context, Result};
use bitcoin::{Address, Network};
use flate2::read::GzDecoder;
use serde::Serialize;
use std::{
    fs::{self, File},
    io::{BufRead, BufReader, Write},
    path::{Path, PathBuf},
    time::{SystemTime, UNIX_EPOCH},
};

const INPUT_FILES: [&str; 3] = [
    "bitcoin-puzzle-bitcoin-all-20261208.csv",
    "blockchair_bitcoin_addresses_latest (1).tsv.gz",
    "rich_addresses.txt",
];

#[derive(Debug, Clone, Serialize)]
pub struct SourceAudit {
    pub file: String,
    pub exists: bool,
    pub size_bytes: u64,
    pub rows: u64,
    pub valid_addresses: u64,
    pub invalid_rows: u64,
    pub invalid_row_samples: Vec<u64>,
    pub error: Option<String>,
}

#[derive(Debug, Clone, Serialize)]
pub struct TargetAuditReport {
    pub created_unix_seconds: u64,
    pub target_directory: String,
    pub total_rows: u64,
    pub total_valid_addresses: u64,
    pub total_invalid_rows: u64,
    pub sources: Vec<SourceAudit>,
    pub notes: Vec<String>,
}

fn is_valid_mainnet_address(value: &str) -> bool {
    value.trim().parse::<Address<bitcoin::address::NetworkUnchecked>>()
        .and_then(|address| address.require_network(Network::Bitcoin)).is_ok()
}

fn record_address(source: &mut SourceAudit, row: u64, value: &str) {
    let address = value.trim();
    if is_valid_mainnet_address(address) {
        source.valid_addresses += 1;
    } else {
        source.invalid_rows += 1;
        if source.invalid_row_samples.len() < 10 {
            source.invalid_row_samples.push(row);
        }
    }
}

fn audit_csv(path: &Path, source: &mut SourceAudit) -> Result<()> {
    let mut reader = csv::ReaderBuilder::new()
        .flexible(true)
        .from_path(path)
        .with_context(|| format!("open CSV {}", path.display()))?;

    let headers = reader.headers().context("read CSV header")?.clone();
    let address_index = headers
        .iter()
        .position(|header| header.trim().eq_ignore_ascii_case("address"))
        .context("CSV has no 'address' column")?;

    for (index, row) in reader.records().enumerate() {
        let row_number = index as u64 + 2;
        source.rows += 1;
        match row {
            Ok(record) => {
                let value = record.get(address_index).unwrap_or_default();
                record_address(source, row_number, value);
            }
            Err(_) => {
                source.invalid_rows += 1;
                if source.invalid_row_samples.len() < 10 {
                    source.invalid_row_samples.push(row_number);
                }
            }
        }
    }
    Ok(())
}

fn audit_text_reader<R: BufRead>(reader: R, source: &mut SourceAudit, has_header: bool) -> Result<()> {
    for (index, line) in reader.lines().enumerate() {
        let row_number = index as u64 + 1;
        let line = line.context("read input line")?;
        let trimmed = line.trim();
        if index == 0 && has_header {
            continue;
        }
        if trimmed.is_empty() || trimmed.starts_with('#') {
            continue;
        }
        source.rows += 1;
        let address = trimmed.split_whitespace().next().unwrap_or_default();
        record_address(source, row_number, address);
    }
    Ok(())
}

fn audit_one(target_dir: &Path, filename: &str) -> SourceAudit {
    let path = target_dir.join(filename);
    let metadata = match fs::metadata(&path) {
        Ok(value) => value,
        Err(error) => {
            return SourceAudit {
                file: filename.to_owned(),
                exists: false,
                size_bytes: 0,
                rows: 0,
                valid_addresses: 0,
                invalid_rows: 0,
                invalid_row_samples: Vec::new(),
                error: Some(error.to_string()),
            };
        }
    };

    let mut source = SourceAudit {
        file: filename.to_owned(),
        exists: true,
        size_bytes: metadata.len(),
        rows: 0,
        valid_addresses: 0,
        invalid_rows: 0,
        invalid_row_samples: Vec::new(),
        error: None,
    };

    let result = if filename.ends_with(".csv") {
        audit_csv(&path, &mut source)
    } else if filename.ends_with(".tsv.gz") {
        File::open(&path)
            .map(GzDecoder::new)
            .map(BufReader::new)
            .context("open/decompress GZIP TSV")
            .and_then(|reader| audit_text_reader(reader, &mut source, true))
    } else {
        File::open(&path)
            .map(BufReader::new)
            .context("open TXT")
            .and_then(|reader| audit_text_reader(reader, &mut source, false))
    };

    if let Err(error) = result {
        source.error = Some(format!("{error:#}"));
    }
    source
}

pub fn run_target_audit(root: &Path) -> Result<(TargetAuditReport, PathBuf)> {
    let target_dir = root.join("target");
    let results_dir = root.join("results");
    fs::create_dir_all(&results_dir)
        .with_context(|| format!("create results directory {}", results_dir.display()))?;

    let sources: Vec<SourceAudit> = INPUT_FILES
        .iter()
        .map(|filename| audit_one(&target_dir, filename))
        .collect();

    let total_rows = sources.iter().map(|source| source.rows).sum();
    let total_valid_addresses = sources.iter().map(|source| source.valid_addresses).sum();
    let total_invalid_rows = sources.iter().map(|source| source.invalid_rows).sum();

    let report = TargetAuditReport {
        created_unix_seconds: SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap_or_default()
            .as_secs(),
        target_directory: target_dir.display().to_string(),
        total_rows,
        total_valid_addresses,
        total_invalid_rows,
        sources,
        notes: vec![
            "Only public address fields are read; CSV private_key and other secret columns are ignored.".to_owned(),
            "GZIP input is streamed and is not expanded into a temporary file.".to_owned(),
            "This audit validates/imports public-address datasets only; it does not search for private keys.".to_owned(),
            "Duplicate counting is intentionally omitted to keep memory use bounded for multi-gigabyte files.".to_owned(),
        ],
    };

    let report_path = results_dir.join("test_report.json");
    let mut output = File::create(&report_path)
        .with_context(|| format!("create report {}", report_path.display()))?;
    serde_json::to_writer_pretty(&mut output, &report)?;
    output.write_all(b"\n")?;
    output.sync_all()?;

    Ok((report, report_path))
}

#[cfg(test)]
mod tests {
    use super::*;
    use bitcoin::{
        secp256k1::{Secp256k1, SecretKey},
        Address, Network, PrivateKey, PublicKey,
    };

    #[test]
    fn known_scalar_derives_three_valid_mainnet_addresses() {
        let secret = SecretKey::from_slice(&[1u8; 32]).unwrap();
        let secp = Secp256k1::new();
        let secp_public = secret.public_key(&secp);
        let public = PublicKey::new(secp_public);
        let legacy = Address::p2pkh(&public, Network::Bitcoin);
        let compressed = bitcoin::CompressedPublicKey(secp_public);
        let nested = Address::p2shwpkh(&compressed, Network::Bitcoin);
        let native = Address::p2wpkh(&compressed, bitcoin::address::KnownHrp::Mainnet);

        for address in [legacy.to_string(), nested.to_string(), native.to_string()] {
            assert!(is_valid_mainnet_address(&address));
        }

        let private = PrivateKey::new(secret, Network::Bitcoin);
        assert!(!private.to_wif().is_empty());
    }

    #[test]
    fn audit_reports_missing_sources_without_panicking() {
        let temp = tempfile::tempdir().unwrap();
        let (report, path) = run_target_audit(temp.path()).unwrap();
        assert_eq!(report.sources.len(), 3);
        assert!(report.sources.iter().all(|source| !source.exists));
        assert!(path.exists());
    }
}
