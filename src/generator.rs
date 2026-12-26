use anyhow::{Context, Result};
use bitcoin::{
    secp256k1::{Secp256k1, SecretKey},
    Address, Network, PrivateKey, PublicKey,
};
use serde::Serialize;
use std::{
    fs::{self, File},
    io::{BufWriter, Write},
    path::{Path, PathBuf},
    time::{SystemTime, UNIX_EPOCH},
};

pub const BATCH_SIZE: usize = 256;

#[derive(Serialize)]
struct GeneratedAddress {
    index: usize,
    private_key_hex: String,
    wif_compressed: String,
    public_key_compressed: String,
    legacy: String,
    nested_segwit: String,
    native_segwit: String,
}

pub fn generate_batch(output_dir: &Path) -> Result<PathBuf> {
    fs::create_dir_all(output_dir)
        .with_context(|| format!("create output directory {}", output_dir.display()))?;

    let stamp = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .context("system clock is before UNIX epoch")?
        .as_nanos();
    let output_path = output_dir.join(format!("nexus3_btc_256_{stamp}.jsonl"));
    let file = File::create(&output_path)
        .with_context(|| format!("create {}", output_path.display()))?;
    let mut writer = BufWriter::new(file);

    let secp = Secp256k1::new();

    for index in 1..=BATCH_SIZE {
        let secret = random_secret_key()?;
        let secp_public = secret.public_key(&secp);
        let public = PublicKey::new(secp_public);
        let private = PrivateKey::new(secret, Network::Bitcoin);

        let legacy = Address::p2pkh(&public, Network::Bitcoin);
        let nested = Address::p2shwpkh(&public, Network::Bitcoin)
            .context("derive nested SegWit address")?;
        let native = Address::p2wpkh(&public, Network::Bitcoin)
            .context("derive native SegWit address")?;

        let record = GeneratedAddress {
            index,
            private_key_hex: hex::encode(secret.secret_bytes()),
            wif_compressed: private.to_wif(),
            public_key_compressed: hex::encode(public.to_bytes()),
            legacy: legacy.to_string(),
            nested_segwit: nested.to_string(),
            native_segwit: native.to_string(),
        };

        serde_json::to_writer(&mut writer, &record)?;
        writer.write_all(b"\n")?;
    }

    writer.flush()?;
    writer.get_ref().sync_all()?;
    Ok(output_path)
}

fn random_secret_key() -> Result<SecretKey> {
    loop {
        let mut bytes = [0u8; 32];
        getrandom::getrandom(&mut bytes).context("obtain cryptographically secure randomness")?;
        if let Ok(secret) = SecretKey::from_slice(&bytes) {
            return Ok(secret);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::{BufRead, BufReader};

    #[test]
    fn generates_exactly_256_valid_mainnet_records() {
        let temp = tempfile::tempdir().unwrap();
        let path = generate_batch(temp.path()).unwrap();
        let reader = BufReader::new(File::open(path).unwrap());
        let rows: Vec<String> = reader.lines().map(Result::unwrap).collect();
        assert_eq!(rows.len(), BATCH_SIZE);

        for (index, row) in rows.iter().enumerate() {
            let value: serde_json::Value = serde_json::from_str(row).unwrap();
            assert_eq!(value["index"].as_u64(), Some(index as u64 + 1));
            assert!(value["private_key_hex"].as_str().unwrap().len() == 64);
            assert!(value["legacy"].as_str().unwrap().starts_with('1'));
            assert!(value["nested_segwit"].as_str().unwrap().starts_with('3'));
            assert!(value["native_segwit"].as_str().unwrap().starts_with("bc1q"));
        }
    }
}
