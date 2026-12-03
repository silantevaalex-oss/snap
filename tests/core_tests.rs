use snapshot::{database::Database, matching, normalize::normalize_value};
use std::path::Path;

#[test]
fn exact_match_finds_only_equal_values() {
    let dir=tempfile::tempdir().unwrap();
    let mut db=Database::open(&dir.path().join("test.sqlite")).unwrap();
    let a=db.create_source("A","a").unwrap();
    let b=db.create_source("B","b").unwrap();
    db.add_one_for_test(a,"1BoatSLRHtKNngkdXEeobR76b53LETtpyT",1).unwrap();
    db.add_one_for_test(a,"not-in-b",2).unwrap();
    db.add_one_for_test(b,"1BoatSLRHtKNngkdXEeobR76b53LETtpyT",1).unwrap();
    db.add_one_for_test(b,"different",2).unwrap();
    assert_eq!(matching::count_matches(&db.conn,a,b).unwrap(),1);
}

#[test]
fn repeated_value_does_not_inflate_unique_match_count() {
    let dir=tempfile::tempdir().unwrap();
    let mut db=Database::open(&dir.path().join("test.sqlite")).unwrap();
    let a=db.create_source("A","a").unwrap();
    let b=db.create_source("B","b").unwrap();
    db.add_one_for_test(a,"same",1).unwrap();
    db.add_one_for_test(a,"same",2).unwrap();
    db.add_one_for_test(b,"same",1).unwrap();
    assert_eq!(matching::count_matches(&db.conn,a,b).unwrap(),1);
}

#[test]
fn normalization_is_conservative() {
    assert_eq!(normalize_value("  bc1qAbC  ").as_deref(),Some("bc1qAbC"));
    assert_eq!(normalize_value(" ABCDEF0123456789ABCDEF0123456789ABCDEF01 ").as_deref(),
               Some("abcdef0123456789abcdef0123456789abcdef01"));
}
