use snapshot::{database::Database, matching};
use std::{fs, path::PathBuf, time::Instant};

fn main() {
    let rows = std::env::var("SNAPSHOT_BENCH_ROWS").ok().and_then(|v|v.parse::<usize>().ok()).unwrap_or(250_000);
    let root = std::env::var_os("SNAPSHOT_BENCH_DIR").map(PathBuf::from)
        .unwrap_or_else(std::env::temp_dir).join(format!("snapshot-match-bench-{}",std::process::id()));
    fs::create_dir_all(&root).expect("create benchmark directory");
    let db_path=root.join("matching.sqlite");
    let mut db=Database::open(&db_path).expect("open database");
    let left=db.create_source("left",root.join("left.txt").to_str().unwrap()).unwrap();
    let right=db.create_source("right",root.join("right.txt").to_str().unwrap()).unwrap();
    let start=Instant::now();
    for base in (0..rows).step_by(10_000) {
        let end=(base+10_000).min(rows);
        let batch:Vec<_>=(base..end).map(|i|{
            let value=format!("{i:040x}");
            (value.clone(),value,i as u64+1,"opaque20_hex".to_string())
        }).collect();
        db.insert_batch(left,&batch).unwrap();
        db.insert_batch(right,&batch).unwrap();
    }
    let insert_seconds=start.elapsed().as_secs_f64().max(0.000001);
    let match_start=Instant::now();
    let count=matching::count_matches(&db.conn,left,right).unwrap();
    let match_seconds=match_start.elapsed().as_secs_f64().max(0.000001);
    let page_start=Instant::now();
    let (_,page)=matching::page_matches(&db.conn,left,right,"","",false,100,0).unwrap();
    let page_seconds=page_start.elapsed().as_secs_f64().max(0.000001);
    println!("{{\"benchmark\":\"matching\",\"rows_per_source\":{rows},\"insert_seconds\":{insert_seconds:.6},\"insert_rows_per_sec\":{:.0},\"matches\":{count},\"count_seconds\":{match_seconds:.6},\"match_rows_per_sec\":{:.0},\"page_rows\":{},\"page_seconds\":{page_seconds:.6}}}",
        (rows*2) as f64/insert_seconds,count as f64/match_seconds,page.len());
    assert_eq!(count,rows as u64);
    assert_eq!(page.len(),rows.min(100));
    drop(db);
    let _=fs::remove_dir_all(root);
}
