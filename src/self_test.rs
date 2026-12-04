use anyhow::{ensure, Context, Result};
use std::{fs, path::PathBuf, time::{SystemTime, UNIX_EPOCH}};

use crate::{database::Database, matching, multi_matching};

struct TempDatabase(PathBuf);

impl Drop for TempDatabase {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

/// Run deterministic end-to-end checks against the real SQLite matching engine.
pub fn run_matching_self_test() -> Result<()> {
    let nonce = SystemTime::now().duration_since(UNIX_EPOCH)?.as_nanos();
    let root = std::env::temp_dir().join(format!(
        "snapshot-matching-selftest-{}-{nonce}",
        std::process::id()
    ));
    fs::create_dir_all(&root).with_context(|| format!("create test directory {}", root.display()))?;
    let _cleanup = TempDatabase(root.clone());
    let mut db = Database::open(&root.join("self-test.sqlite"))?;

    let left = db.create_source("self-test-left", root.join("left.csv").to_str().context("left path is not UTF-8")?)?;
    let middle = db.create_source("self-test-middle", root.join("middle.csv").to_str().context("middle path is not UTF-8")?)?;
    let right = db.create_source("self-test-right", root.join("right.csv").to_str().context("right path is not UTF-8")?)?;

    let rows = |values: &[&str], field: &str| {
        values.iter().enumerate().map(|(index, value)| {
            ((*value).to_string(), (*value).to_string(), (index + 1) as u64, field.to_string())
        }).collect::<Vec<_>>()
    };
    db.insert_batch(left, &rows(&["alpha", "beta", "left-only"], "legacy"))?;
    db.insert_batch(middle, &rows(&["alpha", "gamma", "middle-only"], "native_segwit"))?;
    db.insert_batch(right, &rows(&["beta", "gamma", "right-only"], "nested_segwit"))?;

    let pair_count = matching::count_matches(&db.conn, left, middle)?;
    ensure!(pair_count == 1, "pairwise count expected 1, got {pair_count}");
    let (page_count, pair_rows) = matching::page_matches(&db.conn, left, middle, "", "", false, 10, 0)?;
    ensure!(page_count == 1 && pair_rows.len() == 1, "pairwise result page expected one row");
    ensure!(pair_rows[0].value == "alpha", "pairwise result expected exact value alpha");
    ensure!(
        pair_rows[0].left_source == left
            && pair_rows[0].right_source == middle
            && pair_rows[0].left_field == "legacy"
            && pair_rows[0].right_field == "native_segwit",
        "pairwise provenance metadata mismatch"
    );
    println!("[PASS] pairwise exact match, count, and source provenance");

    let multi_count = multi_matching::count_multi_matches(&db.conn, &[left, middle, right])?;
    ensure!(multi_count == 3, "multi-source count expected 3, got {multi_count}");
    let (multi_page_count, multi_rows) =
        multi_matching::page_multi_matches(&db.conn, &[left, middle, right], "", false, 10, 0)?;
    ensure!(
        multi_page_count == 3 && multi_rows.len() == 3,
        "multi-source result page expected three exact values"
    );
    for row in &multi_rows {
        ensure!(row.sources.len() == 2, "value {} should have exactly two source hits", row.value);
    }
    println!("[PASS] multi-source exact matching and provenance");

    let reverse_count = matching::count_matches(&db.conn, middle, left)?;
    ensure!(reverse_count == pair_count, "pairwise count changed when source order was reversed");
    println!("[PASS] source-order invariance");
    println!("MATCHING SELF-TEST: PASS (3 checks)");
    Ok(())
}
