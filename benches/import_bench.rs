//! Reproducible, dependency-light importer benchmark.
//! Run: cargo bench --bench import_bench
//! Results are measurements, not promised throughput; use the target D: drive.
use snapshot::{database::Database, importer};
use std::{fs, hint::black_box, path::PathBuf, time::Instant};

const ADDRESSES: [&str; 4] = [
    "1BoatSLRHtKNngkdXEeobR76b53LETtpyT",
    "1BitcoinEaterAddressDontSendf59kuE",
    "3J98t1WpEZ73CNmQviecrnyiWrnqRhWNLy",
    "1CounterpartyXXXXXXXXXXXXXXXUWLpVr",
];

fn run_case(root: &std::path::Path, label: &str, extension: &str, rows: usize, encode: impl Fn(usize) -> String) {
    let input = root.join(format!("{label}.{extension}"));
    let mut contents = String::new();
    for i in 0..rows {
        contents.push_str(&encode(i));
        contents.push('\n');
    }
    fs::write(&input, contents.as_bytes()).expect("write benchmark fixture");
    let db_path = root.join(format!("{label}.sqlite"));
    let mut db = Database::open(&db_path).expect("open benchmark database");
    let start = Instant::now();
    let stats = importer::import_file(&mut db, &input, label).expect("benchmark import");
    let elapsed = start.elapsed();
    let seconds = elapsed.as_secs_f64().max(0.000_001);
    println!(
        "{{\"case\":\"{}\",\"input_bytes\":{},\"records\":{},\"inserted\":{},\"duplicates\":{},\"errors\":{},\"seconds\":{:.6},\"records_per_sec\":{:.0},\"mib_per_sec\":{:.2}}}",
        label,
        stats.bytes_total,
        stats.records_read,
        stats.records_inserted,
        stats.duplicates,
        stats.errors,
        seconds,
        stats.records_read as f64 / seconds,
        stats.bytes_read as f64 / 1_048_576.0 / seconds,
    );
    black_box(stats);
    drop(db);
    let _ = fs::remove_file(input);
    let _ = fs::remove_file(db_path);
    let _ = fs::remove_file(PathBuf::from(root).join(format!("{label}.sqlite-wal")));
    let _ = fs::remove_file(PathBuf::from(root).join(format!("{label}.sqlite-shm")));
}

fn main() {
    let rows = std::env::var("SNAPSHOT_BENCH_ROWS")
        .ok().and_then(|v| v.parse::<usize>().ok()).unwrap_or(250_000);
    let root = std::env::var_os("SNAPSHOT_BENCH_DIR")
        .map(PathBuf::from)
        .unwrap_or_else(std::env::temp_dir)
        .join(format!("snapshot-bench-{}", std::process::id()));
    fs::create_dir_all(&root).expect("create benchmark directory");
    println!("Snapshot importer benchmark; rows={rows}; directory={}", root.display());
    run_case(&root, "txt", "txt", rows, |i| ADDRESSES[i % ADDRESSES.len()].to_string());
    run_case(&root, "csv", "csv", rows, |i| if i == 0 { "address,sequence".to_string() } else { format!("{},{}", ADDRESSES[i % ADDRESSES.len()], i) });
    run_case(&root, "jsonl", "jsonl", rows, |i| format!("{{\"address\":\"{}\",\"local_id\":{i}}}", ADDRESSES[i % ADDRESSES.len()]));
    run_case(&root, "hex_unique", "hex", rows, |i| format!("{i:040x}"));
    let _ = fs::remove_dir_all(root);
}
