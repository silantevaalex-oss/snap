use anyhow::{anyhow, Context, Result};
use bitcoin::{
    secp256k1::{Secp256k1, SecretKey},
    Address, Network, PrivateKey, PublicKey,
};
use serde::Serialize;
use std::{
    fs::{self, OpenOptions},
    io::{BufWriter, Write},
    path::{Path, PathBuf},
    time::{SystemTime, UNIX_EPOCH},
};

pub const BATCH_SIZE: usize = 256;

#[derive(Debug, Clone, Serialize)]
pub struct GeneratedAddress {
    pub index: usize,
    pub private_key_hex: String,
    pub wif_compressed: String,
    pub public_key_compressed: String,
    pub legacy: String,
    pub nested_segwit: String,
    pub native_segwit: String,
}

#[derive(Debug, Clone, Serialize)]
pub struct MatchRecord {
    pub target_address: String,
    pub matched_format: String,
    #[serde(flatten)]
    pub generated: GeneratedAddress,
}

#[derive(Debug)]
pub struct GenerationReport {
    pub batch_file: PathBuf,
    pub match_file: Option<PathBuf>,
    pub generated: usize,
    pub matches: usize,
}

pub fn generate_batch(output_dir: &Path, target_address: Option<&str>) -> Result<GenerationReport> {
    fs::create_dir_all(output_dir)
        .with_context(|| format!("create output directory {}", output_dir.display()))?;

    // Validate the target before generating keys or creating output files.
    let target = match target_address.map(str::trim).filter(|s| !s.is_empty()) {
        Some(value) => {
            let parsed = value.parse::<Address<_>>().and_then(|address| address.require_network(Network::Bitcoin))
                .context("target must be a valid Bitcoin mainnet address with a correct checksum")?;
            Some(parsed.to_string())
        }
        None => None,
    };

    let stamp = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .context("system clock is before UNIX epoch")?
        .as_nanos();
    let batch_file = output_dir.join(format!("nexus3_btc_256_{stamp}.jsonl"));
    let file = OpenOptions::new().write(true).create_new(true).open(&batch_file)
        .with_context(|| format!("create {}", batch_file.display()))?;
    let mut writer = BufWriter::new(file);
    let secp = Secp256k1::new();
    let mut matches = Vec::new();

    for index in 1..=BATCH_SIZE {
        let secret = random_secret_key()?;
        let secp_public = secret.public_key(&secp);
        let public = PublicKey::new(secp_public);
        let compressed = bitcoin::CompressedPublicKey(secp_public);
        let private = PrivateKey::new(secret, Network::Bitcoin);

        let legacy = Address::p2pkh(&public, Network::Bitcoin).to_string();
        let nested = Address::p2shwpkh(&compressed, Network::Bitcoin).to_string();
        let native = Address::p2wpkh(&compressed, bitcoin::address::KnownHrp::Mainnet).to_string();

        let record = GeneratedAddress {
            index,
            private_key_hex: hex::encode(secret.secret_bytes()),
            wif_compressed: private.to_wif(),
            public_key_compressed: hex::encode(public.to_bytes()),
            legacy,
            nested_segwit: nested,
            native_segwit: native,
        };

        if let Some(target) = target.as_deref() {
            if let Some(format) = match_format(&record, target) {
                matches.push(MatchRecord {
                    target_address: target.to_owned(),
                    matched_format: format.to_owned(),
                    generated: record.clone(),
                });
            }
        }

        serde_json::to_writer(&mut writer, &record)?;
        writer.write_all(b"\n")?;
    }

    writer.flush()?;
    writer.get_ref().sync_all()?;
    drop(writer);

    let match_file = if matches.is_empty() {
        None
    } else {
        let path = output_dir.join(format!("nexus3_MATCHES_{stamp}.jsonl"));
        let file = OpenOptions::new().write(true).create_new(true).open(&path)
            .with_context(|| format!("create match report {}", path.display()))?;
        let mut match_writer = BufWriter::new(file);
        for hit in &matches {
            serde_json::to_writer(&mut match_writer, hit)?;
            match_writer.write_all(b"\n")?;
        }
        match_writer.flush()?;
        match_writer.get_ref().sync_all()?;
        Some(path)
    };

    Ok(GenerationReport {
        batch_file,
        match_file,
        generated: BATCH_SIZE,
        matches: matches.len(),
    })
}

fn match_format(record: &GeneratedAddress, target: &str) -> Option<&'static str> {
    if record.legacy == target {
        Some("legacy")
    } else if record.nested_segwit == target {
        Some("nested_segwit")
    } else if record.native_segwit == target {
        Some("native_segwit")
    } else {
        None
    }
}

fn random_secret_key() -> Result<SecretKey> {
    loop {
        let mut bytes = [0u8; 32];
        getrandom::getrandom(&mut bytes).map_err(|error| anyhow!("obtain cryptographically secure randomness: {error}"))?;
        if let Ok(secret) = SecretKey::from_slice(&bytes) {
            return Ok(secret);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::{fs::File, io::{BufRead, BufReader}};

    fn sample_record() -> GeneratedAddress {
        GeneratedAddress {
            index: 1,
            private_key_hex: "00".repeat(32),
            wif_compressed: "sample".to_owned(),
            public_key_compressed: "02".to_owned() + &"00".repeat(32),
            legacy: "1SampleLegacyAddress".to_owned(),
            nested_segwit: "3SampleNestedAddress".to_owned(),
            native_segwit: "bc1qsampleaddress".to_owned(),
        }
    }

    #[test]
    fn exact_match_identifies_each_supported_address_format() {
        let record = sample_record();
        assert_eq!(match_format(&record, &record.legacy), Some("legacy"));
        assert_eq!(match_format(&record, &record.nested_segwit), Some("nested_segwit"));
        assert_eq!(match_format(&record, &record.native_segwit), Some("native_segwit"));
        assert_eq!(match_format(&record, "1samplelegacyaddress"), None);
        assert_eq!(match_format(&record, "not-an-address"), None);
    }

    #[test]
    fn generates_exactly_256_valid_mainnet_records_without_match() {
        let temp = tempfile::tempdir().unwrap();
        let report = generate_batch(temp.path(), None).unwrap();
        assert_eq!(report.generated, BATCH_SIZE);
        assert_eq!(report.matches, 0);
        assert!(report.match_file.is_none());
        let reader = BufReader::new(File::open(report.batch_file).unwrap());
        let rows: Vec<String> = reader.lines().map(|line| line.unwrap()).collect();
        assert_eq!(rows.len(), BATCH_SIZE);
        for (index, row) in rows.iter().enumerate() {
            let value: serde_json::Value = serde_json::from_str(row).unwrap();
            assert_eq!(value["index"].as_u64(), Some(index as u64 + 1));
            assert_eq!(value["private_key_hex"].as_str().unwrap().len(), 64);
            assert!(value["legacy"].as_str().unwrap().starts_with('1'));
            assert!(value["nested_segwit"].as_str().unwrap().starts_with('3'));
            assert!(value["native_segwit"].as_str().unwrap().starts_with("bc1q"));
        }
    }

    #[test]
    fn rejects_invalid_or_non_mainnet_target_before_writing() {
        let temp = tempfile::tempdir().unwrap();
        assert!(generate_batch(temp.path(), Some("not-an-address")).is_err());
        assert_eq!(fs::read_dir(temp.path()).unwrap().count(), 0);
    }
}
