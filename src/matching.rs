use anyhow::{Context, Result};
use rusqlite::{params, Connection};
use std::{fs::{self, File, OpenOptions}, path::{Path, PathBuf}};

use crate::model::MatchRow;

struct ExportFileGuard {
    path: PathBuf,
    keep: bool,
}

impl ExportFileGuard {
    fn create(path: &Path) -> Result<(File, Self)> {
        let file = OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(path)
            .with_context(|| format!("create export file {}", path.display()))?;
        Ok((file, Self { path: path.to_path_buf(), keep: false }))
    }

    fn commit(&mut self) {
        self.keep = true;
    }
}

impl Drop for ExportFileGuard {
    fn drop(&mut self) {
        if !self.keep {
            let _ = fs::remove_file(&self.path);
        }
    }
}

pub fn count_matches(conn:&Connection,left:i64,right:i64)->Result<u64>{
    // Each source has a UNIQUE(source_id, value) index, so DISTINCT is
    // redundant and would force an avoidable temporary B-tree on large sets.
    let n:i64=conn.query_row(
        "SELECT COUNT(*) FROM records a
         INNER JOIN records b ON b.value=a.value
         WHERE a.source_id=?1 AND b.source_id=?2",
        params![left,right],|r|r.get(0))?;
    Ok(n as u64)
}

/// Return one bounded page of exact matches, with optional substring filtering.
#[allow(clippy::too_many_arguments)]
pub fn page_matches(
    conn: &Connection,
    left: i64,
    right: i64,
    query: &str,
    field_filter: &str,
    descending: bool,
    limit: usize,
    offset: usize,
) -> Result<(u64, Vec<MatchRow>)> {
    let query = query.trim();
    let total: i64 = conn.query_row(
        "SELECT COUNT(*) FROM records a
         INNER JOIN records b ON b.value=a.value
         WHERE a.source_id=?1 AND b.source_id=?2
           AND (?3='' OR instr(a.value,?3)>0)
           AND (?4='' OR a.field_name=?4 OR b.field_name=?4)",
        params![left,right,query,field_filter],
        |row| row.get(0),
    )?;
    // Bound pagination and prevent usize-to-SQLite integer wraparound.
    let limit = limit.clamp(1, 500);
    let offset = offset.min(i64::MAX as usize);
    let order = if descending { "DESC" } else { "ASC" };
    let sql = format!(
        "SELECT a.value,a.field_name,a.record_no,a.raw_value,
                b.field_name,b.record_no,b.raw_value
         FROM records a
         INNER JOIN records b ON b.value=a.value
         WHERE a.source_id=?1 AND b.source_id=?2
           AND (?3='' OR instr(a.value,?3)>0)
           AND (?4='' OR a.field_name=?4 OR b.field_name=?4)
         ORDER BY a.value {order} LIMIT ?5 OFFSET ?6"
    );
    let mut statement = conn.prepare(&sql)?;
    let rows = statement.query_map(
        params![left,right,query,field_filter,limit as i64,offset as i64],
        |row| Ok(MatchRow {
            value: row.get(0)?,
            left_source: left,
            right_source: right,
            left_field: row.get(1)?,
            left_record_no: row.get::<_,i64>(2)? as u64,
            left_raw: row.get(3)?,
            right_field: row.get(4)?,
            right_record_no: row.get::<_,i64>(5)? as u64,
            right_raw: row.get(6)?,
        }),
    )?;
    Ok((total as u64, rows.collect::<rusqlite::Result<Vec<_>>>()?))
}

pub fn export_matches(conn:&Connection,left:i64,right:i64,path:&Path)->Result<u64>{
    let mut stmt=conn.prepare(
        "SELECT a.value,a.field_name,a.record_no,a.raw_value,b.field_name,b.record_no,b.raw_value
         FROM records a INNER JOIN records b ON b.value=a.value
         WHERE a.source_id=?1 AND b.source_id=?2 ORDER BY a.value"
    )?;
    let mut rows=stmt.query(params![left,right])?;
    let (file, mut guard) = ExportFileGuard::create(path)?;
    let mut w=csv::Writer::from_writer(file);
    w.write_record(["address","left_source_id","left_field","left_record_no","left_raw","right_source_id","right_field","right_record_no","right_raw"])?;
    let mut count=0;
    while let Some(row)=rows.next()?{
        let value:String=row.get(0)?;
        let left_field:String=row.get(1)?;
        let left_no:i64=row.get(2)?;
        let left_raw:String=row.get(3)?;
        let right_field:String=row.get(4)?;
        let right_no:i64=row.get(5)?;
        let right_raw:String=row.get(6)?;
        w.write_record([value,left.to_string(),left_field,left_no.to_string(),left_raw,right.to_string(),right_field,right_no.to_string(),right_raw])?;
        count+=1;
    }
    w.flush()?;
    guard.commit();
    Ok(count)
}


pub fn export_folder_matches(
    conn: &Connection,
    reference_ids: &[i64],
    candidate_ids: &[i64],
    path: &Path,
) -> Result<u64> {
    if reference_ids.is_empty() || candidate_ids.is_empty() {
        anyhow::bail!("обе группы источников должны содержать хотя бы один готовый файл");
    }
    let left_marks = vec!["?"; reference_ids.len()].join(",");
    let right_marks = vec!["?"; candidate_ids.len()].join(",");
    let sql = format!(
        "SELECT a.value,sa.path,a.field_name,a.record_no,a.raw_value,
                sb.path,b.field_name,b.record_no,b.raw_value
         FROM records a
         INNER JOIN records b ON b.value=a.value
         INNER JOIN sources sa ON sa.id=a.source_id
         INNER JOIN sources sb ON sb.id=b.source_id
         WHERE a.source_id IN ({left_marks})
           AND b.source_id IN ({right_marks})
         ORDER BY a.value,sa.name,sb.name"
    );
    let (file, mut guard) = ExportFileGuard::create(path)?;
    let mut writer = csv::Writer::from_writer(file);
    writer.write_record([
        "address","reference_file","reference_field","reference_record_no","reference_raw",
        "candidate_file","candidate_field","candidate_record_no","candidate_raw"
    ])?;
    let values = reference_ids.iter().chain(candidate_ids.iter())
        .copied().map(rusqlite::types::Value::Integer).collect::<Vec<_>>();
    let mut statement = conn.prepare(&sql)?;
    let mut rows = statement.query(rusqlite::params_from_iter(values.iter()))?;
    let mut count = 0u64;
    while let Some(row) = rows.next()? {
        let address: String = row.get(0)?;
        let reference_name: String = row.get(1)?;
        let reference_field: String = row.get(2)?;
        let reference_record: i64 = row.get(3)?;
        let reference_raw: String = row.get(4)?;
        let candidate_name: String = row.get(5)?;
        let candidate_field: String = row.get(6)?;
        let candidate_record: i64 = row.get(7)?;
        let candidate_raw: String = row.get(8)?;
        writer.write_record([
            address,reference_name,reference_field,reference_record.to_string(),reference_raw,
            candidate_name,candidate_field,candidate_record.to_string(),candidate_raw
        ])?;
        count += 1;
    }
    writer.flush()?;
    guard.commit();
    Ok(count)
}

pub fn sample_matches(conn:&Connection,left:i64,right:i64,limit:usize)->Result<Vec<MatchRow>>{
    let limit = limit.clamp(1, 500);
    let mut stmt=conn.prepare(
        "SELECT a.value,a.field_name,a.record_no,a.raw_value,b.field_name,b.record_no,b.raw_value
         FROM records a JOIN records b ON b.value=a.value
         WHERE a.source_id=?1 AND b.source_id=?2 ORDER BY a.value LIMIT ?3"
    )?;
    let values=stmt.query_map(params![left,right,limit as i64],|r|Ok(MatchRow{
        value:r.get(0)?,left_source:left,right_source:right,
        left_field:r.get(1)?,left_record_no:r.get::<_,i64>(2)? as u64,left_raw:r.get(3)?,
        right_field:r.get(4)?,right_record_no:r.get::<_,i64>(5)? as u64,right_raw:r.get(6)?,
    }))?;
    let mut out=Vec::new();
    for value in values { out.push(value?); }
    Ok(out)
}

pub fn export_matches_jsonl(conn:&Connection,left:i64,right:i64,path:&Path)->Result<u64>{
    let mut stmt=conn.prepare(
        "SELECT a.value,a.field_name,a.record_no,a.raw_value,b.field_name,b.record_no,b.raw_value
         FROM records a JOIN records b ON b.value=a.value
         WHERE a.source_id=?1 AND b.source_id=?2 ORDER BY a.value"
    )?;
    let mut rows=stmt.query(params![left,right])?;
    let (file, mut guard) = ExportFileGuard::create(path)?;
    let mut writer=std::io::BufWriter::new(file);
    let mut count=0;
    while let Some(row)=rows.next()?{
        let value:String=row.get(0)?;
        let metadata=serde_json::json!({
            "address":value,"left_source_id":left,"left_field":row.get::<_,String>(1)?,
            "left_record_no":row.get::<_,i64>(2)?,"left_raw":row.get::<_,String>(3)?,
            "right_source_id":right,"right_field":row.get::<_,String>(4)?,
            "right_record_no":row.get::<_,i64>(5)?,"right_raw":row.get::<_,String>(6)?
        });
        serde_json::to_writer(&mut writer,&metadata)?;
        use std::io::Write;
        writer.write_all(b"\n")?;
        count+=1;
    }
    use std::io::Write;
    writer.flush()?;
    guard.commit();
    Ok(count)
}

pub fn export_matches_txt(conn:&Connection,left:i64,right:i64,path:&Path)->Result<u64>{
    let mut stmt=conn.prepare(
        "SELECT a.value FROM records a JOIN records b ON b.value=a.value
         WHERE a.source_id=?1 AND b.source_id=?2 ORDER BY a.value"
    )?;
    let mut rows=stmt.query(params![left,right])?;
    let (file, mut guard) = ExportFileGuard::create(path)?;
    let mut writer=std::io::BufWriter::new(file);
    let mut count=0;
    use std::io::Write;
    while let Some(row)=rows.next()?{
        let value:String=row.get(0)?;
        writeln!(writer,"{value}")?;
        count+=1;
    }
    writer.flush()?;
    guard.commit();
    Ok(count)
}

#[cfg(test)]
mod result_page_tests {
    use super::*;
    use crate::database::Database;

    #[test]
    fn result_field_filter_preserves_source_record_metadata() {
        let dir=tempfile::tempdir().unwrap();
        let mut db=Database::open(&dir.path().join("metadata.sqlite")).unwrap();
        let left=db.create_source("left",dir.path().join("left.txt").to_str().unwrap()).unwrap();
        let right=db.create_source("right",dir.path().join("right.txt").to_str().unwrap()).unwrap();
        let value="0000000000000000000000000000000000000001".to_string();
        db.insert_batch(left,&[(value.clone(),value.clone(),42,"legacy".into())]).unwrap();
        db.insert_batch(right,&[(value.clone(),value.clone(),77,"native_segwit".into())]).unwrap();
        let (count,rows)=page_matches(&db.conn,left,right,"","legacy",false,10,0).unwrap();
        assert_eq!(count,1);
        assert_eq!(rows[0].left_field,"legacy");
        assert_eq!(rows[0].right_field,"native_segwit");
        assert_eq!(rows[0].left_record_no,42);
        assert_eq!(rows[0].right_record_no,77);
        assert_eq!(rows[0].left_raw,value);
    }

    #[test]
    fn exact_match_query_uses_existing_record_indexes() {
        let dir = tempfile::tempdir().unwrap();
        let db = Database::open(&dir.path().join("query-plan.sqlite")).unwrap();
        let mut stmt = db.conn.prepare(
            "EXPLAIN QUERY PLAN
             SELECT a.value
             FROM records a
             JOIN records b ON b.value = a.value
             WHERE a.source_id = ?1 AND b.source_id = ?2
             ORDER BY a.value"
        ).unwrap();
        let plan = stmt.query_map([1_i64, 2_i64], |row| row.get::<_, String>(3))
            .unwrap()
            .collect::<rusqlite::Result<Vec<_>>>()
            .unwrap()
            .join(" | ");
        assert!(
            plan.contains("INDEX"),
            "exact matching should use an index, actual query plan: {plan}"
        );
        assert!(
            !plan.contains("SCAN a") && !plan.contains("SCAN b"),
            "exact matching must not full-scan records aliases: {plan}"
        );
    }

    #[test]
    fn result_pages_filter_sort_and_limit_exact_matches() {
        let dir = tempfile::tempdir().unwrap();
        let mut db = Database::open(&dir.path().join("results.sqlite")).unwrap();
        let left = db.create_source("left", dir.path().join("left.txt").to_str().unwrap()).unwrap();
        let right = db.create_source("right", dir.path().join("right.txt").to_str().unwrap()).unwrap();
        db.add_one_for_test(left, "1BoatSLRHtKNngkdXEeobR76b53LETtpyT", 1).unwrap();
        db.add_one_for_test(left, "3J98t1WpEZ73CNmQviecrnyiWrnqRhWNLy", 2).unwrap();
        db.add_one_for_test(right, "1BoatSLRHtKNngkdXEeobR76b53LETtpyT", 1).unwrap();
        db.add_one_for_test(right, "3J98t1WpEZ73CNmQviecrnyiWrnqRhWNLy", 2).unwrap();

        let (count, rows) = page_matches(&db.conn, left, right, "Boat", "", false, 1, 0).unwrap();
        assert_eq!(count, 1);
        assert_eq!(rows.len(), 1);
        assert_eq!(rows[0].value, "1BoatSLRHtKNngkdXEeobR76b53LETtpyT");

        let (count, rows) = page_matches(&db.conn, left, right, "", "", true, 1, 1).unwrap();
        assert_eq!(count, 2);
        assert_eq!(rows.len(), 1);
        assert_eq!(rows[0].value, "1BoatSLRHtKNngkdXEeobR76b53LETtpyT");
    }
    #[test]
    fn folder_export_matches_each_candidate_against_all_reference_sources() {
        let dir = tempfile::tempdir().unwrap();
        let mut db = Database::open(&dir.path().join("folder.sqlite")).unwrap();
        let reference_a = db.create_source("reference-a", dir.path().join("ref-a.txt").to_str().unwrap()).unwrap();
        let reference_b = db.create_source("reference-b", dir.path().join("ref-b.txt").to_str().unwrap()).unwrap();
        let candidate_a = db.create_source("candidate-a", dir.path().join("candidate-a.txt").to_str().unwrap()).unwrap();
        let candidate_b = db.create_source("candidate-b", dir.path().join("candidate-b.txt").to_str().unwrap()).unwrap();
        db.add_one_for_test(reference_a, "1BoatSLRHtKNngkdXEeobR76b53LETtpyT", 1).unwrap();
        db.add_one_for_test(reference_b, "3J98t1WpEZ73CNmQviecrnyiWrnqRhWNLy", 1).unwrap();
        db.add_one_for_test(candidate_a, "1BoatSLRHtKNngkdXEeobR76b53LETtpyT", 7).unwrap();
        db.add_one_for_test(candidate_b, "3J98t1WpEZ73CNmQviecrnyiWrnqRhWNLy", 9).unwrap();
        let output = dir.path().join("folder-matches.csv");
        let count = export_folder_matches(
            &db.conn,
            &[reference_a, reference_b],
            &[candidate_a, candidate_b],
            &output,
        ).unwrap();
        assert_eq!(count, 2);
        let contents = std::fs::read_to_string(output).unwrap();
        assert!(contents.contains("ref-a.txt"));
        assert!(contents.contains("candidate-b.txt"));
    }

}
