use snapshot::{database::Database, importer::{import_file, import_file_with_progress}, model::ImportStats};
use std::sync::{Arc,Mutex,atomic::AtomicBool};
use std::{fs, io::Write, path::Path};
use flate2::{write::GzEncoder, Compression};

#[test]
fn jsonl_indexes_only_address_fields_not_metadata_or_private_material() {
    let dir = tempfile::tempdir().unwrap();
    let input = dir.path().join("fixture.jsonl");
    let json = concat!(
        "{\"local_id\":\"row-1\",\"value\":\"METADATA_VALUE\",",
        "\"priv_hex\":\"0123456789abcdef0123456789abcdef01234567\",",
        "\"wif_compressed\":\"L1privateWifFixture\",",
        "\"address\":\"1BoatSLRHtKNngkdXEeobR76b53LETtpyT\",",
        "\"legacy\":\"1BitcoinEaterAddressDontSendf59kuE\",",
        "\"nested_segwit\":\"3NestedFixture\",",
        "\"native_segwit\":\"bc1nativefixture\"}\n"
    );
    fs::write(&input, json).unwrap();

    let mut db = Database::open(&dir.path().join("snapshot.sqlite")).unwrap();
    let stats = import_file(&mut db, Path::new(&input), "fixture").unwrap();

    assert_eq!(stats.records_inserted, 2);
    let values: Vec<String> = {
        let mut stmt = db.conn.prepare("SELECT value FROM records ORDER BY value").unwrap();
        stmt.query_map([], |row| row.get(0)).unwrap()
            .collect::<rusqlite::Result<Vec<_>>>().unwrap()
    };
    assert_eq!(values.len(), 2);
    assert!(!values.iter().any(|v| v == "METADATA_VALUE"));
    assert!(!values.iter().any(|v| v.starts_with("0123456789")));
    assert!(!values.iter().any(|v| v == "L1privateWifFixture"));
}

#[test]
fn csv_does_not_index_value_or_wif_columns() {
    let dir = tempfile::tempdir().unwrap();
    let input = dir.path().join("fixture.csv");
    fs::write(&input, "address,value,wif,legacy,nested_segwit\n1BoatSLRHtKNngkdXEeobR76b53LETtpyT,METADATA_VALUE,L1privateWifFixture,1BitcoinEaterAddressDontSendf59kuE,3InvalidFixture\n").unwrap();

    let mut db = Database::open(&dir.path().join("snapshot.sqlite")).unwrap();
    let stats = import_file(&mut db, Path::new(&input), "fixture").unwrap();

    assert_eq!(stats.records_inserted, 2);
    assert_eq!(stats.errors, 1);
    let metadata_count: i64 = db.conn.query_row(
        "SELECT COUNT(*) FROM records WHERE value IN ('METADATA_VALUE','L1privateWifFixture')",
        [], |row| row.get(0)
    ).unwrap();
    assert_eq!(metadata_count, 0);
}

#[test]
fn unknown_extension_is_rejected_without_creating_a_source() {
    let dir = tempfile::tempdir().unwrap();
    let input = dir.path().join("unrecognized.payload");
    fs::write(&input, "1ExampleAddressFixture\n").unwrap();

    let mut db = Database::open(&dir.path().join("snapshot.sqlite")).unwrap();
    assert!(import_file(&mut db, Path::new(&input), "unknown").is_err());
    assert!(db.sources().unwrap().is_empty());
}

#[test]
fn csv_without_address_columns_is_rejected_and_rolled_back() {
    let dir = tempfile::tempdir().unwrap();
    let input = dir.path().join("metadata.csv");
    fs::write(&input, "local_id,value,wif\nrow-1,123,L1fixture\n").unwrap();

    let mut db = Database::open(&dir.path().join("snapshot.sqlite")).unwrap();
    assert!(import_file(&mut db, Path::new(&input), "metadata-only").is_err());
    assert!(db.sources().unwrap().is_empty());
}

#[test]
fn gzip_header_is_preserved_and_compressed_text_imports() {
    let dir = tempfile::tempdir().unwrap();
    let input = dir.path().join("addresses.txt.gz");
    let file = fs::File::create(&input).unwrap();
    let mut encoder = GzEncoder::new(file, Compression::default());
    encoder.write_all(b"1BoatSLRHtKNngkdXEeobR76b53LETtpyT\n").unwrap();
    encoder.finish().unwrap();

    let mut db = Database::open(&dir.path().join("snapshot.sqlite")).unwrap();
    let stats = import_file(&mut db, Path::new(&input), "gzip-fixture").unwrap();
    assert_eq!(stats.records_inserted, 1);
    assert_eq!(stats.errors, 0);
    assert!(stats.bytes_read > 0);
}

#[test]
fn cancelled_import_rolls_back_partial_source() {
    let dir=tempfile::tempdir().unwrap();
    let input=dir.path().join("cancel.jsonl");
    fs::write(&input, "{\"address\":\"1BoatSLRHtKNngkdXEeobR76b53LETtpyT\"}\n").unwrap();
    let mut db=Database::open(&dir.path().join("snapshot.sqlite")).unwrap();
    let progress=Arc::new(Mutex::new(ImportStats::default()));
    let cancel=Arc::new(AtomicBool::new(true));
    assert!(import_file_with_progress(&mut db,Path::new(&input),"cancel",progress,cancel).is_err());
    assert!(db.sources().unwrap().is_empty());
}

#[test]
fn unverified_binary_format_is_rejected_without_creating_a_source() {
    let dir = tempfile::tempdir().unwrap();
    let input = dir.path().join("all.bin");
    fs::write(&input, [0u8; 40]).unwrap();

    let mut db = Database::open(&dir.path().join("snapshot.sqlite")).unwrap();
    let error = import_file(&mut db, Path::new(&input), "unverified-bin").unwrap_err();

    assert!(error.to_string().contains("BIN format is not verified"));
    assert!(db.sources().unwrap().is_empty());
}

#[test]
fn csv_utf8_bom_does_not_hide_address_header() {
    let dir = tempfile::tempdir().unwrap();
    let input = dir.path().join("bom.csv");
    fs::write(&input, "\u{feff}address,value\n1BoatSLRHtKNngkdXEeobR76b53LETtpyT,metadata\n").unwrap();
    let mut db = Database::open(&dir.path().join("snapshot.sqlite")).unwrap();
    let stats = import_file(&mut db, Path::new(&input), "bom-csv").unwrap();
    assert_eq!(stats.records_read, 1);
    assert_eq!(stats.records_inserted, 1);
}

#[test]
fn jsonl_utf8_bom_is_accepted_on_first_record() {
    let dir = tempfile::tempdir().unwrap();
    let input = dir.path().join("bom.jsonl");
    fs::write(&input, "\u{feff}{\"address\":\"1BoatSLRHtKNngkdXEeobR76b53LETtpyT\"}\n").unwrap();
    let mut db = Database::open(&dir.path().join("snapshot.sqlite")).unwrap();
    let stats = import_file(&mut db, Path::new(&input), "bom-jsonl").unwrap();
    assert_eq!(stats.records_read, 1);
    assert_eq!(stats.records_inserted, 1);
}

#[test]
fn text_record_counters_include_invalid_rows() {
    let dir = tempfile::tempdir().unwrap();
    let input = dir.path().join("addresses.txt");
    let mut bytes = b"1BoatSLRHtKNngkdXEeobR76b53LETtpyT\ninvalid-address\n".to_vec();
    bytes.push(0xff);
    bytes.push(b'\n');
    fs::write(&input, bytes).unwrap();
    let mut db = Database::open(&dir.path().join("snapshot.sqlite")).unwrap();
    let stats = import_file(&mut db, Path::new(&input), "counter-fixture").unwrap();
    assert_eq!(stats.records_read, 3);
    assert_eq!(stats.records_inserted, 1);
    assert_eq!(stats.errors, 2);
}

#[test]
fn delimited_rows_with_inconsistent_column_counts_are_logged() {
    let dir = tempfile::tempdir().unwrap();
    let input = dir.path().join("uneven.csv");
    fs::write(
        &input,
        "address,value\n1BoatSLRHtKNngkdXEeobR76b53LETtpyT,metadata\n1BitcoinEaterAddressDontSendf59kuE\n",
    ).unwrap();
    let mut db = Database::open(&dir.path().join("snapshot.sqlite")).unwrap();
    let stats = import_file(&mut db, Path::new(&input), "uneven-csv").unwrap();
    assert_eq!(stats.records_read, 2);
    assert_eq!(stats.records_inserted, 1);
    assert_eq!(stats.errors, 1);
}

#[test]
fn txt_utf8_bom_does_not_hide_first_p2pkh_address() {
    let dir = tempfile::tempdir().unwrap();
    let input = dir.path().join("bom.txt");
    fs::write(&input, "\u{feff}1BoatSLRHtKNngkdXEeobR76b53LETtpyT\n").unwrap();
    let mut db = Database::open(&dir.path().join("snapshot.sqlite")).unwrap();
    let stats = import_file(&mut db, Path::new(&input), "bom-txt").unwrap();
    assert_eq!(stats.records_inserted, 1);
}

#[test]
fn hex_utf8_bom_does_not_hide_first_opaque20_value() {
    let dir = tempfile::tempdir().unwrap();
    let input = dir.path().join("bom.hex");
    fs::write(&input, "\u{feff}AABBCCDDEEFF00112233445566778899AABBCCDD\n").unwrap();
    let mut db = Database::open(&dir.path().join("snapshot.sqlite")).unwrap();
    let stats = import_file(&mut db, Path::new(&input), "bom-hex").unwrap();
    assert_eq!(stats.records_inserted, 1);
}
