use snapshot::{database::Database, matching, normalize::normalize_value};

#[test]
fn exact_match_finds_only_equal_values() {
    let dir=tempfile::tempdir().unwrap();
    let mut db=Database::open(&dir.path().join("test.sqlite")).unwrap();
    let a=db.create_source("A","a").unwrap();
    let b=db.create_source("B","b").unwrap();
    db.add_one_for_test(a,"1BoatSLRHtKNngkdXEeobR76b53LETtpyT",1).unwrap();
    db.add_one_for_test(a,"1BitcoinEaterAddressDontSendf59kuE",2).unwrap();
    db.add_one_for_test(b,"1BoatSLRHtKNngkdXEeobR76b53LETtpyT",1).unwrap();
    db.add_one_for_test(b,"3J98t1WpEZ73CNmQviecrnyiWrnqRhWNLy",2).unwrap();
    assert_eq!(matching::count_matches(&db.conn,a,b).unwrap(),1);
}

#[test]
fn repeated_value_does_not_inflate_unique_match_count() {
    let dir=tempfile::tempdir().unwrap();
    let mut db=Database::open(&dir.path().join("test.sqlite")).unwrap();
    let a=db.create_source("A","a").unwrap();
    let b=db.create_source("B","b").unwrap();
    db.add_one_for_test(a,"1BoatSLRHtKNngkdXEeobR76b53LETtpyT",1).unwrap();
    db.add_one_for_test(a,"1BoatSLRHtKNngkdXEeobR76b53LETtpyT",2).unwrap();
    db.add_one_for_test(b,"1BoatSLRHtKNngkdXEeobR76b53LETtpyT",1).unwrap();
    assert_eq!(matching::count_matches(&db.conn,a,b).unwrap(),1);
    assert_eq!(db.sources().unwrap().iter().find(|s|s.id==a).unwrap().record_count,1);
}

#[test]
fn normalization_is_conservative() {
    assert_eq!(normalize_value("  1BoatSLRHtKNngkdXEeobR76b53LETtpyT  ").as_deref(),Some("1BoatSLRHtKNngkdXEeobR76b53LETtpyT"));
    assert_eq!(normalize_value(" ABCDEF0123456789ABCDEF0123456789ABCDEF01 ").as_deref(),
               Some("opaque20:abcdef0123456789abcdef0123456789abcdef01"));
}

#[test]
fn registered_input_paths_are_protected_from_export_overwrite() {
    let dir = tempfile::tempdir().unwrap();
    let input = dir.path().join("input.csv");
    std::fs::write(&input, "address\n").unwrap();
    let mut db = Database::open(&dir.path().join("snapshot.sqlite")).unwrap();
    db.create_source("input", &input.to_string_lossy()).unwrap();
    assert!(db.is_source_path(&input).unwrap());
    assert!(!db.is_source_path(&dir.path().join("results.csv")).unwrap());
}

#[test]
fn export_does_not_overwrite_existing_files() {
    let dir = tempfile::tempdir().unwrap();
    let mut db = Database::open(&dir.path().join("test.sqlite")).unwrap();
    let left = db.create_source("left", "left.csv").unwrap();
    let right = db.create_source("right", "right.csv").unwrap();
    let output = dir.path().join("existing.csv");
    std::fs::write(&output, "preserve this file").unwrap();
    assert!(matching::export_matches(&db.conn, left, right, &output).is_err());
    assert_eq!(std::fs::read_to_string(&output).unwrap(), "preserve this file");
}
