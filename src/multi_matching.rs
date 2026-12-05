use anyhow::{bail, Result};
use rusqlite::{params_from_iter, types::Value, Connection};
use std::{path::Path, sync::{Arc, atomic::{AtomicUsize, Ordering}}, thread};
use crate::{database::Database, matching};
use crate::model::{MultiMatchRow, MultiSourceHit};

fn selected_values(ids: &[i64]) -> Result<Vec<Value>> {
    let mut unique = ids.to_vec();
    unique.sort_unstable();
    unique.dedup();
    if unique.len() < 2 { bail!("для multi-source matching выберите минимум два источника"); }
    if unique.len() > 200 { bail!("за один запуск можно сравнить не более 200 источников"); }
    Ok(unique.into_iter().map(Value::Integer).collect())
}

fn placeholders(start: usize, count: usize) -> String { (start..start+count).map(|n| format!("?{n}")).collect::<Vec<_>>().join(",") }

/// Count distinct values present in at least two selected sources.
pub fn count_multi_matches(conn: &Connection, source_ids: &[i64]) -> Result<u64> {
    let ids = selected_values(source_ids)?;
    let sql = format!(
        "SELECT COUNT(*) FROM (
           SELECT value FROM records
           WHERE source_id IN ({})
           GROUP BY value HAVING COUNT(*) >= 2
         )", placeholders(1, ids.len())
    );
    let count: i64 = conn.query_row(&sql, params_from_iter(ids), |row| row.get(0))?;
    Ok(count.max(0) as u64)
}

/// Page unique exact values and retain every matching source's provenance.
pub fn page_multi_matches(
    conn: &Connection, source_ids: &[i64], query: &str,
    descending: bool, limit: usize, offset: usize,
) -> Result<(u64, Vec<MultiMatchRow>)> {
    let ids = selected_values(source_ids)?;
    let marks = placeholders(1, ids.len());
    let filter = query.trim();
    let count_sql = format!(
        "SELECT COUNT(*) FROM (
           SELECT value FROM records WHERE source_id IN ({marks})
             AND (?{}='' OR instr(value,?{})>0)
           GROUP BY value HAVING COUNT(*) >= 2
         )", ids.len()+1, ids.len()+1
    );
    let mut count_values = ids.to_vec();
    count_values.push(Value::Text(filter.to_string()));
    let total: i64 = conn.query_row(&count_sql, params_from_iter(count_values), |r| r.get(0))?;

    // Keep the search argument first, followed by source IDs.
    let order = if descending { "DESC" } else { "ASC" };
    let page_sql = format!(
        "SELECT value FROM records WHERE source_id IN ({marks})
           AND (?{}='' OR instr(value,?{})>0)
         GROUP BY value HAVING COUNT(*)>=2
         ORDER BY value {order} LIMIT ?{} OFFSET ?{}",
        ids.len()+1, ids.len()+1, ids.len()+2, ids.len()+3
    );
    let mut page_values = ids.clone();
    page_values.push(Value::Text(filter.to_string()));
    page_values.push(Value::Integer(limit.min(500) as i64));
    page_values.push(Value::Integer(offset.min(i64::MAX as usize) as i64));
    let mut stmt = conn.prepare(&page_sql)?;
    let values = stmt.query_map(params_from_iter(page_values), |r| r.get::<_, String>(0))?
        .collect::<rusqlite::Result<Vec<_>>>()?;

    // Fetch provenance for the whole page in one bounded query instead of
    // issuing one SQLite round-trip per matched value (N+1 query pattern).
    let mut detail_args = values.iter().cloned().map(Value::Text).collect::<Vec<_>>();
    let value_marks = placeholders(1, detail_args.len());
    let source_start = detail_args.len() + 1;
    detail_args.extend(ids.iter().cloned());
    let detail_sql = format!(
        "SELECT r.value,r.source_id,s.name,r.field_name,r.record_no,r.raw_value
         FROM records r JOIN sources s ON s.id=r.source_id
         WHERE r.value IN ({value_marks})
           AND r.source_id IN ({})
         ORDER BY r.value,s.name,r.record_no",
        placeholders(source_start, ids.len())
    );
    let mut detail = conn.prepare(&detail_sql)?;
    let mut provenance = std::collections::BTreeMap::<String, Vec<MultiSourceHit>>::new();
    let hits = detail.query_map(params_from_iter(detail_args), |r| Ok((
        r.get::<_, String>(0)?,
        MultiSourceHit {
            source_id: r.get(1)?, source_name: r.get(2)?, field_name: r.get(3)?,
            record_no: r.get::<_, i64>(4)?.max(0) as u64, raw_value: r.get(5)?,
        }
    )))?;
    for hit in hits {
        let (value, source) = hit?;
        provenance.entry(value).or_default().push(source);
    }
    let rows = values.into_iter().map(|value| MultiMatchRow {
        sources: provenance.remove(&value).unwrap_or_default(),
        value,
    }).collect();
    Ok((total.max(0) as u64, rows))
}


/// Read indexed values with bounded memory, progress reporting and cooperative cancellation.
pub fn warm_source_indexes_controlled(
    conn: &Connection,
    source_ids: &[i64],
    max_rows_per_source: usize,
    cancel: &std::sync::atomic::AtomicBool,
    mut progress: impl FnMut(u64, u64),
) -> Result<u64> {
    use std::sync::atomic::Ordering;
    let mut ids = source_ids.to_vec();
    ids.sort_unstable();
    ids.dedup();
    if ids.len() < 2 { bail!("для прогрева выберите минимум два источника"); }
    let limit = max_rows_per_source.min(5_000_000) as i64;
    let mut total = 0u64;
    for id in &ids {
        let count: i64 = conn.query_row(
            "SELECT MIN(COUNT(*), ?2) FROM records WHERE source_id=?1",
            rusqlite::params![id, limit],
            |row| row.get(0),
        )?;
        total = total.saturating_add(count.max(0) as u64);
    }
    let mut completed = 0u64;
    progress(completed, total);
    for id in ids {
        if cancel.load(Ordering::Relaxed) { bail!("warmup cancelled by user"); }
        let mut stmt = conn.prepare(
            "SELECT value FROM records INDEXED BY uq_records_source_value
             WHERE source_id=?1 ORDER BY value LIMIT ?2"
        )?;
        let rows = stmt.query_map(rusqlite::params![id, limit], |r| r.get::<_, String>(0))?;
        for row in rows {
            let _ = row?;
            completed += 1;
            if completed.is_multiple_of(1024) || completed == total {
                progress(completed, total);
            }
            if completed.is_multiple_of(4096) && cancel.load(Ordering::Relaxed) {
                bail!("warmup cancelled by user");
            }
        }
        progress(completed, total);
    }
    if cancel.load(Ordering::Relaxed) { bail!("warmup cancelled by user"); }
    Ok(completed)
}

/// Backward-compatible non-cancellable warmup helper.
pub fn warm_source_indexes(conn: &Connection, source_ids: &[i64], max_rows_per_source: usize) -> Result<u64> {
    let cancel = std::sync::atomic::AtomicBool::new(false);
    warm_source_indexes_controlled(conn, source_ids, max_rows_per_source, &cancel, |_, _| {})
}

/// Run independent anchor-vs-source counts with a bounded number of SQLite readers.
pub fn count_anchor_against_many_parallel(
    database_path: &Path, anchor_id: i64, other_ids: &[i64], workers: usize,
) -> Result<Vec<(i64, u64)>> {
    let mut others = other_ids.iter().copied().filter(|id| *id != anchor_id).collect::<Vec<_>>();
    others.sort_unstable();
    others.dedup();
    if others.len() > 200 { bail!("за один запуск можно сравнить не более 200 источников"); }
    if others.is_empty() { bail!("выберите хотя бы один источник для сравнения"); }
    let next = Arc::new(AtomicUsize::new(0));
    let ids = Arc::new(others);
    let path = database_path.to_path_buf();
    let worker_count = workers.clamp(1, 4).min(ids.len());
    let (tx, rx) = crossbeam_channel::unbounded();
    thread::scope(|scope| {
        for _ in 0..worker_count {
            let next = Arc::clone(&next);
            let ids = Arc::clone(&ids);
            let path = path.clone();
            let tx = tx.clone();
            scope.spawn(move || {
                let db = Database::open(&path);
                loop {
                    let index = next.fetch_add(1, Ordering::Relaxed);
                    let Some(&other) = ids.get(index) else { break; };
                    let result = match &db {
                        Ok(db) => matching::count_matches(&db.conn, anchor_id, other),
                        Err(error) => Err(anyhow::anyhow!(error.to_string())),
                    };
                    if tx.send((other, result)).is_err() { break; }
                }
            });
        }
    });
    drop(tx);
    let mut results = Vec::with_capacity(ids.len());
    for (id, count) in rx { results.push((id, count?)); }
    results.sort_by_key(|item| item.0);
    Ok(results)
}

/// Compare every unordered pair of selected sources with a bounded reader pool.
pub fn count_all_pairs_parallel(
    database_path: &Path, source_ids: &[i64], workers: usize,
) -> Result<Vec<(i64, i64, u64)>> {
    let cancel = std::sync::atomic::AtomicBool::new(false);
    count_all_pairs_parallel_controlled(database_path, source_ids, workers, &cancel, |_, _| {})
}

/// Compare every unordered pair with bounded readers, progress and cooperative cancellation.
pub fn count_all_pairs_parallel_controlled(
    database_path: &Path,
    source_ids: &[i64],
    workers: usize,
    cancel: &std::sync::atomic::AtomicBool,
    mut progress: impl FnMut(usize, usize),
) -> Result<Vec<(i64, i64, u64)>> {
    let mut ids = source_ids.to_vec();
    ids.sort_unstable();
    ids.dedup();
    if ids.len() < 2 { bail!("для сравнения всех пар выберите минимум два источника"); }
    if ids.len() > 200 { bail!("за один запуск можно сравнить не более 200 источников"); }
    let mut pairs = Vec::with_capacity(ids.len() * (ids.len() - 1) / 2);
    for (index, &left) in ids.iter().enumerate() {
        for &right in &ids[index + 1..] { pairs.push((left, right)); }
    }
    let next = Arc::new(AtomicUsize::new(0));
    let pairs = Arc::new(pairs);
    let path = database_path.to_path_buf();
    let worker_count = workers.clamp(1, 4).min(pairs.len());
    let (tx, rx) = crossbeam_channel::unbounded();
    let total = pairs.len();
    let mut results = Vec::with_capacity(total);
    progress(0, total);
    thread::scope(|scope| -> Result<()> {
        for _ in 0..worker_count {
            let next = Arc::clone(&next);
            let pairs = Arc::clone(&pairs);
            let path = path.clone();
            let tx = tx.clone();

            scope.spawn(move || {
                let db = Database::open(&path);
                loop {
                    if cancel.load(Ordering::Relaxed) { break; }
                    let index = next.fetch_add(1, Ordering::Relaxed);
                    let Some(&(left, right)) = pairs.get(index) else { break; };
                    let result = match &db {
                        Ok(db) => matching::count_matches(&db.conn, left, right),
                        Err(error) => Err(anyhow::anyhow!(error.to_string())),
                    };
                    if tx.send((left, right, result)).is_err() { break; }
                }
            });
        }
        drop(tx);
        for (left, right, count) in rx {
            results.push((left, right, count?));
            progress(results.len(), total);
        }
        Ok(())
    })?;
    if cancel.load(Ordering::Relaxed) { bail!("all-pairs comparison cancelled by user"); }
    results.sort_by_key(|item| (item.0, item.1));
    Ok(results)
}

/// Stream complete multi-source matches to a file; never buffers the complete result set.
pub fn export_multi_matches(conn: &Connection, source_ids: &[i64], path: &Path, format: &str) -> Result<u64> {
    let cancel = std::sync::atomic::AtomicBool::new(false);
    export_multi_matches_controlled(conn, source_ids, path, format, &cancel, |_, _| {})
}

/// Cancellable streaming export with row-level progress; incomplete files are removed.
pub fn export_multi_matches_controlled(
    conn: &Connection,
    source_ids: &[i64],
    path: &Path,
    format: &str,
    cancel: &std::sync::atomic::AtomicBool,
    mut progress: impl FnMut(u64, u64),
) -> Result<u64> {
    use std::{fs::OpenOptions, io::{BufWriter, Write}};
    let ids = selected_values(source_ids)?;
    let marks = placeholders(1, ids.len());
    let sql = format!(
        "SELECT r.value,s.id,s.name,r.field_name,r.record_no,r.raw_value
         FROM records r JOIN sources s ON s.id=r.source_id
         WHERE r.source_id IN ({marks})
           AND r.value IN (SELECT value FROM records WHERE source_id IN ({marks})
                           GROUP BY value HAVING COUNT(*)>=2)
         ORDER BY r.value,s.name,r.record_no"
    );
    // The SQL reuses the same numbered placeholders in both IN clauses.
    let args = ids.clone();
    // CSV emits one row per source hit; JSONL/TXT emit one row per unique value.
    let total_sql = if format == "csv" {
        format!(
            "SELECT COUNT(*) FROM records WHERE source_id IN ({marks})
             AND value IN (SELECT value FROM records WHERE source_id IN ({marks})
                           GROUP BY value HAVING COUNT(*)>=2)",
            marks = placeholders(1, ids.len())
        )
    } else {
        format!(
            "SELECT COUNT(*) FROM (SELECT value FROM records WHERE source_id IN ({marks})
             GROUP BY value HAVING COUNT(*)>=2)",
            marks = placeholders(1, ids.len())
        )
    };
    let total: i64 = conn.query_row(&total_sql, params_from_iter(ids.clone()), |row| row.get(0))?;
    let total = total.max(0) as u64;
    let mut statement=conn.prepare(&sql)?;
    let mut rows=statement.query(params_from_iter(args))?;
    let file=OpenOptions::new().write(true).create_new(true).open(path)?;
    let mut guard=ExportGuard{path:path.to_path_buf(),keep:false};
    let count=match format {
        "jsonl" => {
            let mut out=BufWriter::new(file);
            let mut current=String::new(); let mut hits=Vec::<serde_json::Value>::new(); let mut count=0u64;
            while let Some(row)=rows.next()? {
                if cancel.load(Ordering::Relaxed) { bail!("export cancelled by user"); }
                let value:String=row.get(0)?;
                if !current.is_empty() && current!=value {
                    serde_json::to_writer(&mut out,&serde_json::json!({"value":current,"sources":hits}))?;
                    out.write_all(b"\n")?; count+=1; progress(count,total); hits=Vec::new();
                }
                current=value;
                hits.push(serde_json::json!({"source_id":row.get::<_,i64>(1)?,"source_name":row.get::<_,String>(2)?,
                    "field":row.get::<_,String>(3)?,"record_no":row.get::<_,i64>(4)?,"raw_value":row.get::<_,String>(5)?}));
            }
            if !current.is_empty() {
                serde_json::to_writer(&mut out,&serde_json::json!({"value":current,"sources":hits}))?;
                out.write_all(b"\n")?; count+=1; progress(count,total);
            }
            out.flush()?; count
        }
        "txt" => {
            let mut out=BufWriter::new(file); let mut previous=String::new(); let mut count=0u64;
            while let Some(row)=rows.next()? {
                if cancel.load(Ordering::Relaxed) { bail!("export cancelled by user"); }
                let value:String=row.get(0)?;
                if value!=previous { writeln!(out,"{value}")?; previous=value; count+=1; progress(count,total); }
            }
            out.flush()?; count
        }
        "csv" => {
            let mut out=csv::Writer::from_writer(file);
            out.write_record(["value","source_id","source_name","field","record_no","raw_value"])?;
            let mut count=0u64;
            while let Some(row)=rows.next()? {
                if cancel.load(Ordering::Relaxed) { bail!("export cancelled by user"); }
                out.write_record([row.get::<_,String>(0)?,row.get::<_,i64>(1)?.to_string(),row.get::<_,String>(2)?,
                    row.get::<_,String>(3)?,row.get::<_,i64>(4)?.to_string(),row.get::<_,String>(5)?])?;
                count+=1;
                if count.is_multiple_of(1024) || count==total { progress(count,total); }
            }
            out.flush()?; count
        }
        _ => bail!("неподдерживаемый формат экспорта: {format}"),
    };
    if cancel.load(Ordering::Relaxed) { bail!("export cancelled by user"); }
    progress(count,total);
    guard.keep=true; Ok(count)
}
struct ExportGuard { path: std::path::PathBuf, keep: bool }
impl Drop for ExportGuard { fn drop(&mut self) { if !self.keep { let _=std::fs::remove_file(&self.path); } } }


#[cfg(test)]
mod tests {
    use super::*;
    use crate::database::Database;

    #[test]
    fn multi_match_grouping_uses_an_existing_record_index() {
        let dir = tempfile::tempdir().unwrap();
        let db = Database::open(&dir.path().join("multi-query-plan.sqlite")).unwrap();
        let mut stmt = db.conn.prepare(
            "EXPLAIN QUERY PLAN
             SELECT value FROM records
             WHERE source_id IN (?1, ?2)
             GROUP BY value HAVING COUNT(*) >= 2
             ORDER BY value LIMIT 100"
        ).unwrap();
        let plan = stmt.query_map([1_i64, 2_i64], |row| row.get::<_, String>(3))
            .unwrap()
            .collect::<rusqlite::Result<Vec<_>>>()
            .unwrap()
            .join(" | ");
        assert!(
            plan.contains("INDEX"),
            "multi-source grouping should use an index, actual query plan: {plan}"
        );
        assert!(
            !plan.contains("SCAN records"),
            "multi-source grouping must not full-scan records: {plan}"
        );
    }

    #[test]
    fn multi_source_groups_unique_values_and_preserves_every_source_hit() {
        let dir = tempfile::tempdir().unwrap();
        let mut db = Database::open(&dir.path().join("multi.sqlite")).unwrap();
        let a = db.create_source("alpha.csv", "alpha.csv").unwrap();
        let b = db.create_source("beta.csv", "beta.csv").unwrap();
        let c = db.create_source("gamma.csv", "gamma.csv").unwrap();
        let x = "0000000000000000000000000000000000000001";
        let y = "0000000000000000000000000000000000000002";
        db.insert_batch(a, &[
            (x.into(), "raw-a".into(), 11, "legacy".into()),
            (x.into(), "raw-a-duplicate".into(), 13, "legacy".into()),
            (y.into(), "raw-y".into(), 12, "hex".into()),
        ]).unwrap();
        db.insert_batch(b, &[(x.into(), "raw-b".into(), 21, "address".into())]).unwrap();
        db.insert_batch(c, &[(x.into(), "raw-c".into(), 31, "native_segwit".into())]).unwrap();

        assert_eq!(count_multi_matches(&db.conn, &[a,b,c]).unwrap(), 1);
        let (total, rows) = page_multi_matches(&db.conn, &[a,b,c], "", false, 10, 0).unwrap();
        assert_eq!(total, 1);
        assert_eq!(rows.len(), 1);
        assert_eq!(rows[0].value, x);
        assert_eq!(rows[0].sources.len(), 3);
        assert_eq!(rows[0].sources[0].record_no, 11);
        assert!(rows[0].sources.iter().any(|hit| hit.source_name == "gamma.csv" && hit.field_name == "native_segwit"));
    }

    #[test]
    fn multi_page_batches_provenance_and_handles_empty_pages() {
        let dir = tempfile::tempdir().unwrap();
        let mut db = Database::open(&dir.path().join("multi-page.sqlite")).unwrap();
        let a = db.create_source("alpha.csv", "alpha.csv").unwrap();
        let b = db.create_source("beta.csv", "beta.csv").unwrap();
        let c = db.create_source("gamma.csv", "gamma.csv").unwrap();
        let first = "0000000000000000000000000000000000000001";
        let second = "0000000000000000000000000000000000000002";
        db.insert_batch(a, &[(first.into(), "first-a".into(), 1, "legacy".into())]).unwrap();
        db.insert_batch(b, &[
            (first.into(), "first-b".into(), 2, "address".into()),
            (second.into(), "second-b".into(), 3, "native_segwit".into()),
        ]).unwrap();
        db.insert_batch(c, &[(second.into(), "second-c".into(), 4, "legacy".into())]).unwrap();

        let (total, page_one) = page_multi_matches(&db.conn, &[a, b, c], "", false, 1, 0).unwrap();
        assert_eq!(total, 2);
        assert_eq!(page_one.len(), 1);
        assert_eq!(page_one[0].value, first);
        assert_eq!(page_one[0].sources.len(), 2);
        assert!(page_one[0].sources.iter().any(|hit| hit.source_name == "alpha.csv"));
        assert!(page_one[0].sources.iter().any(|hit| hit.source_name == "beta.csv"));

        let (_, page_two) = page_multi_matches(&db.conn, &[a, b, c], "", false, 1, 1).unwrap();
        assert_eq!(page_two.len(), 1);
        assert_eq!(page_two[0].value, second);
        assert_eq!(page_two[0].sources.len(), 2);
        assert!(page_two[0].sources.iter().any(|hit| hit.source_name == "gamma.csv"));

        let (empty_total, empty_page) = page_multi_matches(&db.conn, &[a, b, c], "not-present", false, 100, 0).unwrap();
        assert_eq!(empty_total, 0);
        assert!(empty_page.is_empty());
    }

    #[test]
    fn multi_source_requires_two_distinct_sources_and_filters_values() {
        let dir = tempfile::tempdir().unwrap();
        let mut db = Database::open(&dir.path().join("multi-filter.sqlite")).unwrap();
        let a = db.create_source("a", "a").unwrap();
        let b = db.create_source("b", "b").unwrap();
        let x = "000000000000000000000000000000000000000a";
        db.insert_batch(a, &[(x.into(), x.into(), 1, "hex".into())]).unwrap();
        db.insert_batch(b, &[(x.into(), x.into(), 2, "hex".into())]).unwrap();
        assert!(count_multi_matches(&db.conn, &[a]).is_err());
        assert_eq!(page_multi_matches(&db.conn, &[a,b], "000b", false, 10, 0).unwrap().0, 0);
        assert_eq!(count_multi_matches(&db.conn, &[a,a,b]).unwrap(), 1);
    }
}

#[cfg(test)]
mod all_pairs_tests {
    use super::*;
    use crate::database::Database;

    #[test]
    fn all_pairs_returns_each_unordered_pair_once() {
        let dir = tempfile::tempdir().unwrap();
        let mut db = Database::open(&dir.path().join("all-pairs.sqlite")).unwrap();
        let a = db.create_source("a", "a").unwrap();
        let b = db.create_source("b", "b").unwrap();
        let c = db.create_source("c", "c").unwrap();
        let x = "0000000000000000000000000000000000000001";
        let y = "0000000000000000000000000000000000000002";
        db.insert_batch(a, &[(x.into(), x.into(), 1, "hex".into())]).unwrap();
        db.insert_batch(b, &[(x.into(), x.into(), 1, "hex".into())]).unwrap();
        db.insert_batch(c, &[(y.into(), y.into(), 1, "hex".into())]).unwrap();
        let results = count_all_pairs_parallel(&dir.path().join("all-pairs.sqlite"), &[c, b, a, a], 2).unwrap();
        assert_eq!(results, vec![(a, b, 1), (a, c, 0), (b, c, 0)]);
    }
}


#[cfg(test)]
mod warmup_tests {
    use super::*;
    use crate::database::Database;
    use std::sync::atomic::AtomicBool;

    #[test]
    fn warmup_reports_progress_and_reads_bounded_indexed_rows() {
        let dir = tempfile::tempdir().unwrap();
        let mut db = Database::open(&dir.path().join("warmup.sqlite")).unwrap();
        let a = db.create_source("warm-a", "warm-a").unwrap();
        let b = db.create_source("warm-b", "warm-b").unwrap();
        let rows = (0..5).map(|n| (format!("value-{n}"), format!("raw-{n}"), n, "hex".to_string())).collect::<Vec<_>>();
        db.insert_batch(a, &rows).unwrap();
        db.insert_batch(b, &rows).unwrap();
        let cancel = AtomicBool::new(false);
        let mut last = (0, 0);
        let warmed = warm_source_indexes_controlled(&db.conn, &[a, b], 3, &cancel, |done, total| {
            last = (done, total);
        }).unwrap();
        assert_eq!(warmed, 6);
        assert_eq!(last, (6, 6));
    }

    #[test]
    fn multi_export_reports_progress_and_removes_partial_file_on_cancel() {
        let dir = tempfile::tempdir().unwrap();
        let mut db = Database::open(&dir.path().join("export.sqlite")).unwrap();
        let a = db.create_source("export-a", "export-a").unwrap();
        let b = db.create_source("export-b", "export-b").unwrap();
        let value = "0000000000000000000000000000000000000001".to_string();
        db.insert_batch(a, &[(value.clone(), value.clone(), 1, "legacy".into())]).unwrap();
        db.insert_batch(b, &[(value.clone(), value.clone(), 2, "legacy".into())]).unwrap();
        let path = dir.path().join("matches.jsonl");
        let cancel = AtomicBool::new(false);
        let mut last = (0, 0);
        let count = export_multi_matches_controlled(&db.conn, &[a,b], &path, "jsonl", &cancel, |done,total| {
            last = (done,total);
        }).unwrap();
        assert_eq!(count, 1);
        assert_eq!(last, (1,1));
        assert!(path.exists());

        let cancelled_path = dir.path().join("cancelled.csv");
        let cancel = AtomicBool::new(true);
        let result = export_multi_matches_controlled(&db.conn, &[a,b], &cancelled_path, "csv", &cancel, |_,_| {});
        assert!(result.unwrap_err().to_string().contains("export cancelled by user"));
        assert!(!cancelled_path.exists());
    }

    #[test]
    fn all_pairs_reports_progress_and_honors_cancellation() {
        let dir = tempfile::tempdir().unwrap();
        let db_path = dir.path().join("all-pairs.sqlite");
        let mut db = Database::open(&db_path).unwrap();
        let a = db.create_source("pair-a", "pair-a").unwrap();
        let b = db.create_source("pair-b", "pair-b").unwrap();
        drop(db);
        let cancel = AtomicBool::new(false);
        let mut last = (0, 0);
        let rows = count_all_pairs_parallel_controlled(&db_path, &[a,b], 2, &cancel, |done,total| {
            last = (done,total);
        }).unwrap();
        assert_eq!(rows.len(), 1);
        assert_eq!(last, (1,1));

        let cancel = AtomicBool::new(true);
        let result = count_all_pairs_parallel_controlled(&db_path, &[a,b], 2, &cancel, |_,_| {});
        assert!(result.unwrap_err().to_string().contains("all-pairs comparison cancelled by user"));
    }

    #[test]
    fn warmup_honors_cancellation_before_scanning() {
        let dir = tempfile::tempdir().unwrap();
        let mut db = Database::open(&dir.path().join("warmup-cancel.sqlite")).unwrap();
        let a = db.create_source("cancel-a", "cancel-a").unwrap();
        let b = db.create_source("cancel-b", "cancel-b").unwrap();
        let cancel = AtomicBool::new(true);
        let result = warm_source_indexes_controlled(&db.conn, &[a, b], 100, &cancel, |_, _| {});
        assert!(result.unwrap_err().to_string().contains("warmup cancelled by user"));
    }
}
