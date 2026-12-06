use anyhow::{Context, Result};
use std::{
    fs,
    path::{Path, PathBuf},
    sync::{
        atomic::{AtomicBool, Ordering},
        Arc, Mutex,
    },
    time::{SystemTime, UNIX_EPOCH},
};

use crate::{
    database::Database,
    importer,
    matching,
    model::ImportStats,
};

#[derive(Debug, Clone)]
pub struct FolderCompareFile {
    pub path: PathBuf,
    pub size_bytes: u64,
}

#[derive(Debug, Clone, Default)]
pub struct FolderCompareProgress {
    pub phase: String,
    pub current_file: String,
    pub files_done: usize,
    pub files_total: usize,
    pub matches: u64,
}

#[derive(Debug, Clone)]
pub struct FolderMatchPreview {
    pub address: String,
    pub reference_file: String,
    pub candidate_file: String,
}

#[derive(Debug, Clone)]
type FolderCompareWorkResult = (Vec<i64>, Vec<i64>, u64, String, Vec<FolderMatchPreview>);

pub struct FolderCompareSummary {
    pub reference_files: usize,
    pub candidate_files: usize,
    pub indexed_files: usize,
    pub skipped_files: usize,
    pub matches: u64,
    pub output_path: String,
    pub preview: Vec<FolderMatchPreview>,
    pub warnings: Vec<String>,
}

fn normalized(path: &Path) -> PathBuf {
    fs::canonicalize(path).unwrap_or_else(|_| path.to_path_buf())
}

fn is_supported(path: &Path) -> bool {
    let name = path.file_name().and_then(|value| value.to_str()).unwrap_or("").to_ascii_lowercase();
    let logical = name.strip_suffix(".gz").unwrap_or(&name);
    [".csv", ".tsv", ".jsonl", ".ndjson", ".txt", ".hex"]
        .iter().any(|extension| logical.ends_with(extension))
}

fn collect_recursive(
    directory: &Path,
    excluded: Option<&Path>,
    output: &mut Vec<FolderCompareFile>,
) -> Result<()> {
    if !directory.is_dir() {
        return Ok(());
    }
    let excluded = excluded.map(normalized);
    let mut entries = fs::read_dir(directory)
        .with_context(|| format!("не удалось прочитать каталог {}", directory.display()))?
        .collect::<std::io::Result<Vec<_>>>()?;
    entries.sort_by_key(|entry| entry.file_name());
    for entry in entries {
        let path = entry.path();
        let file_type = entry.file_type()?;
        if file_type.is_symlink() {
            continue;
        }
        if file_type.is_dir() {
            if excluded.as_ref().is_some_and(|root| normalized(&path).starts_with(root)) {
                continue;
            }
            collect_recursive(&path, excluded.as_deref(), output)?;
        } else if file_type.is_file() && is_supported(&path) {
            output.push(FolderCompareFile { path, size_bytes: entry.metadata()?.len() });
        }
    }
    Ok(())
}

/// Startup inventory reads only directory entries and metadata; it never opens
/// large file contents, decompresses GZIP, computes hashes or parses records.
pub fn discover_files(directory: &Path, excluded: Option<&Path>) -> Result<Vec<FolderCompareFile>> {
    let mut files = Vec::new();
    collect_recursive(directory, excluded, &mut files)?;
    files.sort_by(|left, right| left.path.cmp(&right.path));
    Ok(files)
}

fn set_phase(
    progress: &Arc<Mutex<FolderCompareProgress>>,
    phase: &str,
    current_file: &str,
    files_done: usize,
    files_total: usize,
) {
    if let Ok(mut state) = progress.lock() {
        state.phase = phase.to_owned();
        state.current_file = current_file.to_owned();
        state.files_done = files_done;
        state.files_total = files_total;
    }
}

#[allow(clippy::too_many_arguments)]
fn index_group(
    db: &mut Database,
    files: &[FolderCompareFile],
    group_name: &str,
    progress: &Arc<Mutex<FolderCompareProgress>>,
    import_progress: &Arc<Mutex<ImportStats>>,
    cancel: &Arc<AtomicBool>,
    done: &mut usize,
    total: usize,
    warnings: &mut Vec<String>,
) -> Result<Vec<i64>> {
    let mut source_ids = Vec::new();
    for file in files {
        if cancel.load(Ordering::Relaxed) {
            anyhow::bail!("сопоставление остановлено пользователем");
        }
        let name = file.path.file_name().and_then(|value| value.to_str())
            .unwrap_or("dataset").to_owned();
        set_phase(progress, &format!("Индексация: {group_name}"), &file.path.display().to_string(), *done, total);
        if let Ok(mut state) = import_progress.lock() {
            *state = ImportStats {
                bytes_total: file.size_bytes,
                message: format!("Файл {} · {}", *done + 1, file.path.display()),
                ..Default::default()
            };
        }
        match importer::import_file_with_progress(
            db, &file.path, &name, Arc::clone(import_progress), Arc::clone(cancel),
        ) {
            Ok(stats) => {
                if stats.source_id > 0 { source_ids.push(stats.source_id); }
            }
            Err(error) => warnings.push(format!("{}: {error:#}", file.path.display())),
        }
        *done += 1;
        set_phase(progress, &format!("Индексация: {group_name}"), &file.path.display().to_string(), *done, total);
    }
    Ok(source_ids)
}

fn read_preview(path: &Path, limit: usize) -> Result<Vec<FolderMatchPreview>> {
    let mut reader = csv::Reader::from_path(path)
        .with_context(|| format!("не удалось прочитать отчёт {}", path.display()))?;
    let mut preview = Vec::new();
    for record in reader.records().take(limit) {
        let record = record?;
        preview.push(FolderMatchPreview {
            address: record.get(0).unwrap_or_default().to_owned(),
            reference_file: record.get(1).unwrap_or_default().to_owned(),
            candidate_file: record.get(5).unwrap_or_default().to_owned(),
        });
    }
    Ok(preview)
}

/// Indexes only new/changed files, then compares every reference source against
/// every candidate source. The caller runs this function on a background worker.
pub fn run_folder_compare(
    db: &mut Database,
    reference_dir: &Path,
    candidate_dir: &Path,
    output_dir: &Path,
    progress: Arc<Mutex<FolderCompareProgress>>,
    import_progress: Arc<Mutex<ImportStats>>,
    cancel: Arc<AtomicBool>,
) -> Result<FolderCompareSummary> {
    let output_dir = normalized(output_dir);
    let reference_files = discover_files(reference_dir, None)?;
    let candidate_files = discover_files(candidate_dir, Some(&output_dir))?;
    if reference_files.is_empty() {
        anyhow::bail!("в D:\\baza не найдено поддерживаемых файлов CSV/TSV/JSONL/TXT/HEX (в том числе GZIP)");
    }
    if candidate_files.is_empty() {
        anyhow::bail!("в D:\\puzzle-lab-v3\\dist\\results не найдено файлов для сопоставления");
    }
    fs::create_dir_all(&output_dir)?;
    let total = reference_files.len() + candidate_files.len();
    let operation_id = db.start_operation(
        "folder comparison",
        &format!("reference_files={};candidate_files={}", reference_files.len(), candidate_files.len()),
    )?;
    let mut warnings = Vec::new();
    let mut done = 0usize;
    let result = (|| -> Result<FolderCompareWorkResult> {
        let reference_ids = index_group(
            db, &reference_files, "эталонной папки", &progress, &import_progress,
            &cancel, &mut done, total, &mut warnings,
        )?;
        let candidate_ids = index_group(
            db, &candidate_files, "папки результатов", &progress, &import_progress,
            &cancel, &mut done, total, &mut warnings,
        )?;
        if reference_ids.is_empty() {
            anyhow::bail!("ни один файл из D:\\baza не удалось проиндексировать: {}", warnings.join(" | "));
        }
        if candidate_ids.is_empty() {
            anyhow::bail!("ни один файл из папки результатов не удалось проиндексировать: {}", warnings.join(" | "));
        }
        if cancel.load(Ordering::Relaxed) {
            anyhow::bail!("сопоставление остановлено пользователем");
        }
        set_phase(&progress, "Поиск точных совпадений", "SQLite · индекс двух папок", total, total);
        let stamp = SystemTime::now().duration_since(UNIX_EPOCH)?.as_nanos();
        let output_path = output_dir.join(format!("matches_{stamp}.csv"));
        let count = matching::export_folder_matches(&db.conn, &reference_ids, &candidate_ids, &output_path)?;
        let preview = read_preview(&output_path, 100)?;
        Ok((reference_ids, candidate_ids, count, output_path.display().to_string(), preview))
    })();
    match result {
        Ok((reference_ids, candidate_ids, count, output_path, preview)) => {
            let _ = db.finish_operation(operation_id, "completed", Some(count), None);
            set_phase(&progress, "Готово", "", total, total);
            if let Ok(mut state) = progress.lock() { state.matches = count; }
            Ok(FolderCompareSummary {
                reference_files: reference_ids.len(),
                candidate_files: candidate_ids.len(),
                indexed_files: reference_ids.len() + candidate_ids.len(),
                skipped_files: warnings.len(),
                matches: count,
                output_path,
                preview,
                warnings,
            })
        }
        Err(error) => {
            let cancelled = cancel.load(Ordering::Relaxed) || error.to_string().contains("остановлено");
            let _ = db.finish_operation(
                operation_id, if cancelled { "cancelled" } else { "failed" }, None, Some(&error.to_string()),
            );
            Err(error)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn inventory_is_fast_and_excludes_output_directory_recursively() {
        let root = tempfile::tempdir().unwrap();
        let candidate = root.path().join("candidate");
        let output = candidate.join("resuits");
        fs::create_dir_all(&output).unwrap();
        fs::write(candidate.join("one.tsv.gz"), b"gzip").unwrap();
        fs::write(candidate.join("ignore.bin"), b"no").unwrap();
        fs::write(output.join("matches.csv"), b"generated").unwrap();
        let files = discover_files(&candidate, Some(&output)).unwrap();
        assert_eq!(files.len(), 1);
        assert!(files[0].path.ends_with("one.tsv.gz"));
        assert_eq!(files[0].size_bytes, 4);
    }
}
