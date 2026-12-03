use snapshot::{database::Database, importer};
use std::{fs, path::PathBuf, sync::{Arc, atomic::{AtomicBool,Ordering}}, thread, time::{Duration,Instant}};
use sysinfo::{Pid, ProcessesToUpdate, System};

fn main() {
    let rows=std::env::var("SNAPSHOT_BENCH_ROWS").ok().and_then(|v|v.parse::<usize>().ok()).unwrap_or(250_000);
    let root=std::env::var_os("SNAPSHOT_BENCH_DIR").map(PathBuf::from).unwrap_or_else(std::env::temp_dir)
        .join(format!("snapshot-resource-bench-{}",std::process::id()));
    fs::create_dir_all(&root).expect("create benchmark directory");
    let input=root.join("addresses.txt");
    let addresses=["1BoatSLRHtKNngkdXEeobR76b53LETtpyT","1BitcoinEaterAddressDontSendf59kuE","3J98t1WpEZ73CNmQviecrnyiWrnqRhWNLy","1CounterpartyXXXXXXXXXXXXXXXUWLpVr"];
    let mut writer=std::io::BufWriter::new(fs::File::create(&input).unwrap());
    use std::io::Write;
    for i in 0..rows { writeln!(writer,"{}",addresses[i%addresses.len()]).unwrap(); }
    writer.flush().unwrap();
    let db_path=root.join("system.sqlite");
    let mut db=Database::open(&db_path).unwrap();
    importer::set_resource_limits(10_000,2,64,256,75);
    let cancel=Arc::new(AtomicBool::new(false));
    let start=Instant::now();
    let mut system=System::new();
    let pid=Pid::from_u32(std::process::id());
    let mut peak_memory=0u64;
    let mut peak_cpu=0f32;
    let worker=thread::spawn(move||{
        importer::import_file_with_progress(&mut db,&input,"system-load-bench",Arc::new(std::sync::Mutex::new(Default::default())),cancel).unwrap()
    });
    while !worker.is_finished() {
        system.refresh_processes(ProcessesToUpdate::Some(&[pid]),true);
        if let Some(process)=system.process(pid) {
            peak_memory=peak_memory.max(process.memory());
            peak_cpu=peak_cpu.max(process.cpu_usage());
        }
        thread::sleep(Duration::from_millis(100));
    }
    let stats=worker.join().unwrap();
    let seconds=start.elapsed().as_secs_f64().max(0.000001);
    println!("{{\"benchmark\":\"system_load\",\"rows\":{},\"seconds\":{seconds:.6},\"records_per_sec\":{:.0},\"peak_rss_bytes\":{peak_memory},\"peak_cpu_percent\":{peak_cpu:.1},\"cpu_target_percent\":75,\"batch_rows\":10000,\"queue_batches\":2}}",
        stats.records_read,stats.records_read as f64/seconds);
    drop(stats);
    let _=fs::remove_dir_all(root);
}
