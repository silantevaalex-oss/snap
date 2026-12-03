use anyhow::Result;
use rusqlite::{params, Connection};
use std::path::Path;

use crate::model::MatchRow;

pub fn count_matches(conn:&Connection,left:i64,right:i64)->Result<u64>{
    let n:i64=conn.query_row(
        "SELECT COUNT(*) FROM (
           SELECT DISTINCT a.value FROM records a
           INNER JOIN records b ON b.value=a.value
           WHERE a.source_id=?1 AND b.source_id=?2
         )",params![left,right],|r|r.get(0))?;
    Ok(n as u64)
}

pub fn export_matches(conn:&Connection,left:i64,right:i64,path:&Path)->Result<u64>{
    let mut stmt=conn.prepare(
        "SELECT DISTINCT a.value FROM records a
         INNER JOIN records b ON b.value=a.value
         WHERE a.source_id=?1 AND b.source_id=?2 ORDER BY a.value"
    )?;
    let mut rows=stmt.query(params![left,right])?;
    let mut w=csv::Writer::from_path(path)?;
    w.write_record(["value","left_source_id","right_source_id"])?;
    let mut count=0;
    while let Some(row)=rows.next()?{
        let value:String=row.get(0)?;
        w.write_record([value,left.to_string(),right.to_string()])?;
        count+=1;
    }
    w.flush()?;
    Ok(count)
}

pub fn sample_matches(conn:&Connection,left:i64,right:i64,limit:usize)->Result<Vec<MatchRow>>{
    let mut stmt=conn.prepare(
        "SELECT DISTINCT a.value FROM records a JOIN records b ON b.value=a.value
         WHERE a.source_id=?1 AND b.source_id=?2 ORDER BY a.value LIMIT ?3"
    )?;
    let values=stmt.query_map(params![left,right,limit as i64],|r|r.get::<_,String>(0))?;
    let mut out=Vec::new();
    for v in values?{out.push(MatchRow{value:v?,left_source:left,right_source:right})}
    Ok(out)
}
