use anyhow::{bail, Result};
use rusqlite::{params_from_iter, types::Value, Connection};
use crate::model::{MultiMatchRow, MultiSourceHit};

fn selected_values(ids: &[i64]) -> Result<Vec<Value>> {
    let mut unique = ids.to_vec();
    unique.sort_unstable();
    unique.dedup();
    if unique.len() < 2 { bail!("для multi-source matching выберите минимум два источника"); }
    if unique.len() > 200 { bail!("за один запуск можно сравнить не более 200 источников"); }
    Ok(unique.into_iter().map(Value::Integer).collect())
}

fn placeholders(count: usize) -> String { std::iter::repeat("?").take(count).collect::<Vec<_>>().join(",") }

/// Count distinct values present in at least two selected sources.
pub fn count_multi_matches(conn: &Connection, source_ids: &[i64]) -> Result<u64> {
    let ids = selected_values(source_ids)?;
    let sql = format!(
        "SELECT COUNT(*) FROM (
           SELECT value FROM records
           WHERE source_id IN ({})
           GROUP BY value HAVING COUNT(DISTINCT source_id) >= 2
         )", placeholders(ids.len())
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
    let marks = placeholders(ids.len());
    let filter = query.trim();
    let count_sql = format!(
        "SELECT COUNT(*) FROM (
           SELECT value FROM records WHERE source_id IN ({marks})
             AND (?1='' OR instr(value,?1)>0)
           GROUP BY value HAVING COUNT(DISTINCT source_id) >= 2
         )"
    );
    let mut count_values = vec![Value::Text(filter.to_string())];
    count_values.extend(ids.iter().cloned());
    let total: i64 = conn.query_row(&count_sql, params_from_iter(count_values), |r| r.get(0))?;

    // Keep the search argument first, followed by source IDs.
    let order = if descending { "DESC" } else { "ASC" };
    let page_sql = format!(
        "SELECT value FROM records WHERE source_id IN ({marks})
           AND (?{}='' OR instr(value,?{})>0)
         GROUP BY value HAVING COUNT(DISTINCT source_id)>=2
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

    let detail_sql = format!(
        "SELECT r.source_id,s.name,r.field_name,r.record_no,r.raw_value
         FROM records r JOIN sources s ON s.id=r.source_id
         WHERE r.value=?1 AND r.source_id IN ({marks})
         ORDER BY s.name,r.record_no"
    );
    let mut detail = conn.prepare(&detail_sql)?;
    let mut rows = Vec::with_capacity(values.len());
    for value in values {
        let mut args = vec![Value::Text(value.clone())];
        args.extend(ids.iter().cloned());
        let hits = detail.query_map(params_from_iter(args), |r| Ok(MultiSourceHit {
            source_id: r.get(0)?, source_name: r.get(1)?, field_name: r.get(2)?,
            record_no: r.get::<_, i64>(3)?.max(0) as u64, raw_value: r.get(4)?,
        }))?.collect::<rusqlite::Result<Vec<_>>>()?;
        rows.push(MultiMatchRow { value, sources: hits });
    }
    Ok((total.max(0) as u64, rows))
}
