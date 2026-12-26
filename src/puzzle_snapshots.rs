use anyhow::{Context, Result};
use bitcoin::{Address, Network};
use std::{fs, path::{Path,PathBuf}};

#[derive(Debug,Clone,Default)]
pub struct SnapshotScan {
    pub files_seen: usize,
    pub files_read: usize,
    pub records_seen: u64,
    pub matches: Vec<SnapshotMatch>,
    pub unsupported: Vec<String>,
}
#[derive(Debug,Clone)]
pub struct SnapshotMatch {
    pub file: PathBuf,
    pub line: u64,
    pub address: String,
}

/// Creates the user drop-folder and scans supported snapshot text files for an exact
/// Bitcoin mainnet address. .sv files are accepted only when their payload is UTF-8
/// text; binary .sv layouts are deliberately not guessed.
pub fn scan_folder(folder:&Path,target:&str)->Result<SnapshotScan>{
    let target=target.trim();
    let parsed=Address::parse_checksummed(target,Some(Network::Bitcoin))
        .context("target must be a valid Bitcoin mainnet address")?;
    let target=parsed.to_string();
    fs::create_dir_all(folder).with_context(||format!("create {}",folder.display()))?;
    let mut report=SnapshotScan::default();
    let entries=fs::read_dir(folder)?;
    for entry in entries {
        let entry=entry?;
        let path=entry.path();
        if !path.is_file(){continue}
        let ext=path.extension().and_then(|v|v.to_str()).unwrap_or("").to_ascii_lowercase();
        if !["sv","txt","csv"].contains(&ext.as_str()){continue}
        report.files_seen+=1;
        let bytes=fs::read(&path)?;
        let text=match std::str::from_utf8(&bytes){
            Ok(v)=>v,
            Err(_) => {report.unsupported.push(path.display().to_string());continue;}
        };
        report.files_read+=1;
        if ext=="csv" {
            let mut reader=csv::ReaderBuilder::new().flexible(true).from_reader(text.as_bytes());
            let headers=reader.headers()?.clone();
            let wanted=["address","value","legacy","legacy_uncompressed","nested_segwit","native_segwit","target_address"];
            let cols:Vec<usize>=headers.iter().enumerate()
                .filter(|(_,h)|wanted.contains(&h.trim().to_ascii_lowercase().as_str()))
                .map(|(i,_)|i).collect();
            if cols.is_empty(){report.unsupported.push(path.display().to_string());continue}
            for (idx,row) in reader.records().enumerate(){
                let row=row?;
                report.records_seen+=1;
                for col in &cols {
                    if let Some(value)=row.get(*col){
                        if value.trim()==target {
                            report.matches.push(SnapshotMatch{file:path.clone(),line:idx as u64+2,address:target.clone()});
                        }
                    }
                }
            }
        } else {
            for (idx,line) in text.lines().enumerate(){
                report.records_seen+=1;
                for token in line.split(|c:char| c.is_whitespace()||matches!(c,','|';'|'|'|'\"'|'\''|'['|']'|'{'|'}')){
                    let token=token.trim_matches(|c:char|matches!(c,':'|'='|'(' | ')'));
                    if token==target {
                        report.matches.push(SnapshotMatch{file:path.clone(),line:idx as u64+1,address:target.clone()});
                    }
                }
            }
        }
    }
    Ok(report)
}

#[cfg(test)]
mod tests{
    use super::*;
    #[test]
    fn exact_match_in_text_snapshot(){
        let dir=tempfile::tempdir().unwrap();
        let target="1BoatSLRHtKNngkdXEeobR76b53LETtpyT";
        fs::write(dir.path().join("sample.txt"),format!("header\n{target}\n")).unwrap();
        let report=scan_folder(dir.path(),target).unwrap();
        assert_eq!(report.matches.len(),1);
        assert_eq!(report.matches[0].line,2);
    }
}
