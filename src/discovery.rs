use std::{fs, path::{Path, PathBuf}};

/// Only filenames explicitly approved by the Snapshot 2.0 specification are
/// auto-discovered. Discovery never starts an import by itself.
pub const KNOWN_SOURCE_FILES: &[&str] = &[
    "all.bin.gz",
    "all.blf.gz",
    "all.hex.gz",
    "bitcoin-v1.txt.gz",
    "blockchair_bitcoin_addresses_latest.tsv.gz",
];

#[derive(Debug, Clone)]
pub struct DiscoveredFile {
    pub name: String,
    pub path: PathBuf,
    pub size_bytes: u64,
    pub gzip_signature: bool,
    pub supported: bool,
    pub note: String,
}

pub fn discover_known_sources(directory: &Path) -> std::io::Result<Vec<DiscoveredFile>> {
    let mut found = Vec::new();
    if !directory.is_dir() {
        return Ok(found);
    }

    for name in KNOWN_SOURCE_FILES {
        let path = directory.join(name);
        if !path.is_file() {
            continue;
        }

        let metadata = fs::metadata(&path)?;
        let mut signature = [0u8; 2];
        let gzip_signature = {
            use std::io::Read;
            let mut file = fs::File::open(&path)?;
            file.read_exact(&mut signature).is_ok() && signature == [0x1f, 0x8b]
        };

        let (supported, note) = match *name {
            "all.bin.gz" => (false, "Нужна проверка структуры BIN; автоматически не импортируется"),
            "all.blf.gz" => (false, "Формат BLF не установлен; импорт отключён"),
            "all.hex.gz" => (false, "Импорт отключён до подтверждения длины и структуры записей"),
            "bitcoin-v1.txt.gz" => (false, "Импорт отключён до проверки Base58Check P2PKH и version byte"),
            "blockchair_bitcoin_addresses_latest.tsv.gz" => (false, "Импорт отключён до проверки реальных заголовков и схемы"),
            _ => (false, "Неизвестный формат"),
        };

        found.push(DiscoveredFile {
            name: (*name).to_owned(),
            path,
            size_bytes: metadata.len(),
            gzip_signature,
            supported: supported && gzip_signature,
            note: if gzip_signature { note.to_owned() } else {
                "Ожидалась GZIP-сигнатура; файл не будет импортирован".to_owned()
            },
        });
    }

    Ok(found)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Write;

    #[test]
    fn discovers_only_whitelisted_names_and_checks_gzip_magic() {
        let dir = tempfile::tempdir().unwrap();
        let mut known = fs::File::create(dir.path().join("all.blf.gz")).unwrap();
        known.write_all(&[0x1f, 0x8b, 0x08, 0x00]).unwrap();
        fs::write(dir.path().join("unlisted.jsonl"), "{}\n").unwrap();

        let found = discover_known_sources(dir.path()).unwrap();
        assert_eq!(found.len(), 1);
        assert_eq!(found[0].name, "all.blf.gz");
        assert!(!found[0].supported);
        assert!(found[0].gzip_signature);
    }
}
