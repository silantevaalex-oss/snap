use anyhow::{Context, Result};
use rusqlite::{params, Connection, OptionalExtension, TransactionBehavior};
use std::path::{Path, PathBuf};

use crate::{model::SourceInfo, normalize::normalize_value};

pub struct Database {
    pub conn: Connection,
    data_dir: PathBuf,
}

/// Structured operation history row for the UI and diagnostics.
#[derive(Debug, Clone)]
pub struct OperationEntry {
    pub id: i64,
    pub kind: String,
    pub details: String,
    pub status: String,
    pub started_at: String,
    pub finished_at: Option<String>,
    pub result_count: Option<i64>,
    pub error: Option<String>,
    pub duration_ms: Option<f64>,
}

/// One rejected input record, linked to its original source.
#[derive(Debug, Clone)]
pub struct ImportErrorEntry {
    pub source_name: String,
    pub record_no: i64,
    pub message: String,
}

fn normalized_path_key(path: &Path) -> String {
    let absolute = if path.is_absolute() {
        path.to_path_buf()
    } else {
        std::env::current_dir().unwrap_or_default().join(path)
    };
    let normalized = if let Ok(path) = std::fs::canonicalize(&absolute) {
        path
    } else {
        let parent = absolute.parent().unwrap_or(Path::new("."));
        let parent = std::fs::canonicalize(parent).unwrap_or_else(|_| parent.to_path_buf());
        let file_name = absolute.file_name().unwrap_or_else(|| std::ffi::OsStr::new(""));
        parent.join(file_name)
    };
    normalized.to_string_lossy().replace('/', "\\").to_lowercase()
}

impl Database {
    pub fn open(path: &Path) -> Result<Self> {
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent)?;
        }
        let conn = Connection::open(path).context("open SQLite database")?;
        conn.busy_timeout(std::time::Duration::from_secs(30))?;
        conn.execute_batch(
            "PRAGMA journal_mode=WAL;
             PRAGMA synchronous=NORMAL;
             PRAGMA temp_store=FILE;
             PRAGMA foreign_keys=ON;
             PRAGMA cache_size=-65536;
             CREATE TABLE IF NOT EXISTS sources(
               id INTEGER PRIMARY KEY,
               name TEXT NOT NULL,
               path TEXT NOT NULL,
               created_at TEXT NOT NULL DEFAULT CURRENT_TIMESTAMP,
               record_count INTEGER NOT NULL DEFAULT 0
             );
             CREATE TABLE IF NOT EXISTS records(
               id INTEGER PRIMARY KEY,
               source_id INTEGER NOT NULL REFERENCES sources(id) ON DELETE CASCADE,
               value TEXT NOT NULL,
               raw_value TEXT NOT NULL,
               record_no INTEGER NOT NULL,
               field_name TEXT NOT NULL DEFAULT ''
             );
             CREATE INDEX IF NOT EXISTS idx_records_value ON records(value);
             CREATE TABLE IF NOT EXISTS import_errors(
               id INTEGER PRIMARY KEY,
               source_id INTEGER NOT NULL REFERENCES sources(id) ON DELETE CASCADE,
               record_no INTEGER NOT NULL,
               message TEXT NOT NULL
             );
             CREATE TABLE IF NOT EXISTS checkpoints(
               source_id INTEGER PRIMARY KEY REFERENCES sources(id) ON DELETE CASCADE,
               record_no INTEGER NOT NULL,
               byte_offset INTEGER NOT NULL DEFAULT 0
             );
             CREATE TABLE IF NOT EXISTS operation_journal(
               id INTEGER PRIMARY KEY,
               kind TEXT NOT NULL,
               details TEXT NOT NULL DEFAULT '',
               status TEXT NOT NULL,
               started_at TEXT NOT NULL DEFAULT (strftime('%Y-%m-%d %H:%M:%f','now')),
               finished_at TEXT,
               result_count INTEGER,
               error TEXT
             );
             CREATE INDEX IF NOT EXISTS idx_operation_journal_started
               ON operation_journal(id DESC);"
        )?;
        let schema_version: i64 = conn.query_row("PRAGMA user_version", [], |row| row.get(0))?;
        if schema_version < 2 {
            conn.execute_batch(
                "BEGIN IMMEDIATE;
                 DELETE FROM records
                   WHERE id NOT IN (SELECT MIN(id) FROM records GROUP BY source_id, value);
                 CREATE UNIQUE INDEX IF NOT EXISTS uq_records_source_value ON records(source_id, value);
                 UPDATE sources SET record_count = (
                   SELECT COUNT(*) FROM records WHERE records.source_id = sources.id
                 );
                 PRAGMA user_version=2;
                 COMMIT;"
            )?;
        }
        if schema_version < 3 {
            conn.execute_batch(
                "ALTER TABLE sources ADD COLUMN content_sha256 TEXT;
                 ALTER TABLE sources ADD COLUMN status TEXT NOT NULL DEFAULT 'pending';
                 CREATE UNIQUE INDEX IF NOT EXISTS uq_sources_content_sha256
                   ON sources(content_sha256) WHERE content_sha256 IS NOT NULL;
                 PRAGMA user_version=3;"
            )?;
        }
        if schema_version < 4 {
            conn.execute_batch(
                "DELETE FROM import_errors
                   WHERE id NOT IN (
                     SELECT MIN(id) FROM import_errors GROUP BY source_id,record_no,message
                   );
                 CREATE UNIQUE INDEX IF NOT EXISTS uq_import_errors_source_record_message
                   ON import_errors(source_id,record_no,message);
                 PRAGMA user_version=4;"
            )?;
        }
        if schema_version < 5 {
            // Before lifecycle tracking existed, imported sources had no status.
            // Backfill only legacy/default-pending rows; never overwrite paused,
            // running, or failed states from newer versions.
            conn.execute_batch(
                "BEGIN IMMEDIATE;
                 UPDATE sources
                    SET status = CASE WHEN record_count > 0 THEN 'completed' ELSE 'pending' END
                  WHERE status = 'pending';
                 PRAGMA user_version=5;
                 COMMIT;"
            )?;
        }
        if schema_version < 6 {
            // Identical file contents in different folders are distinct comparison
            // sources; do not collapse them under a globally unique fingerprint.
            conn.execute_batch(
                "DROP INDEX IF EXISTS uq_sources_content_sha256;
                 PRAGMA user_version=6;"
            )?;
        }
        // The unique (source_id, value) index already serves source-scoped
        // lookups; the older non-unique duplicate index only wastes disk.
        conn.execute_batch("DROP INDEX IF EXISTS idx_records_source_value;")?;
        Ok(Self { conn, data_dir: path.parent().unwrap_or(Path::new(".")).to_path_buf() })
    }

    /// Return free bytes on the volume that stores the SQLite database.
    pub fn available_data_space(&self) -> Result<u64> {
        Ok(fs2::available_space(&self.data_dir)?)
    }

    /// Delete one source and its indexed rows. Active imports are never removable.
    pub fn delete_source(&mut self, source_id: i64) -> Result<()> {
        let status: Option<String> = self.conn.query_row(
            "SELECT status FROM sources WHERE id=?1", [source_id], |row| row.get(0)
        ).optional()?;
        let Some(status) = status else {
            anyhow::bail!("источник #{source_id} не найден");
        };
        if status == "running" {
            anyhow::bail!("нельзя удалить источник во время импорта");
        }
        let tx = self.conn.transaction_with_behavior(TransactionBehavior::Immediate)?;
        tx.execute("DELETE FROM sources WHERE id=?1", [source_id])?;
        tx.commit()?;
        Ok(())
    }

    pub fn completed_source_for_path_fingerprint(
        &self,
        path: &Path,
        fingerprint: &str,
    ) -> Result<Option<(i64, u64)>> {
        let candidate = normalized_path_key(path);
        let mut statement = self.conn.prepare(
            "SELECT id,path,record_count FROM sources
             WHERE content_sha256=?1 AND status='completed'"
        )?;
        let rows = statement.query_map([fingerprint], |row| Ok((
            row.get::<_, i64>(0)?,
            row.get::<_, String>(1)?,
            row.get::<_, i64>(2)?,
        )))?;
        for row in rows {
            let (id, existing_path, count) = row?;
            if normalized_path_key(Path::new(&existing_path)) == candidate {
                return Ok(Some((id, count.max(0) as u64)));
            }
        }
        Ok(None)
    }

    pub fn create_source(&mut self, name: &str, path: &str) -> Result<i64> {
        self.create_source_fingerprinted(name, path, None)
    }

    /// Register a source by canonical path. Content fingerprints identify a
    /// particular version at that path; equal content in different folders is
    /// deliberately kept as separate sources for cross-folder comparison.
    pub fn create_source_fingerprinted(
        &mut self,
        name: &str,
        path: &str,
        fingerprint: Option<&str>,
    ) -> Result<i64> {
        let candidate_key = normalized_path_key(Path::new(path));
        {
            let mut statement = self.conn.prepare(
                "SELECT id,path,content_sha256,status FROM sources"
            )?;
            let rows = statement.query_map([], |row| Ok((
                row.get::<_, i64>(0)?,
                row.get::<_, String>(1)?,
                row.get::<_, Option<String>>(2)?,
                row.get::<_, String>(3)?,
            )))?;
            let existing_rows = rows.collect::<rusqlite::Result<Vec<_>>>()?;
            drop(statement);
            for (id, existing_path, existing_hash, _status) in existing_rows {
                let same_path = normalized_path_key(Path::new(&existing_path)) == candidate_key;
                let same_content = fingerprint.is_some() && existing_hash.as_deref() == fingerprint;
                if same_path {
                    if same_content { return Ok(id); }
                    if fingerprint.is_none() {
                        anyhow::bail!("этот путь уже зарегистрирован; для изменения набора используйте потоковую переиндексацию");
                    }
                    self.conn.execute("DELETE FROM sources WHERE id=?1", [id])?;
                    break;
                }
                // The same bytes in another folder are still a separate source:
                // folder comparison must retain both sides of the comparison.
            }
        }
        self.conn.execute(
            "INSERT INTO sources(name,path,content_sha256,status) VALUES(?1,?2,?3,'running')",
            params![name,path,fingerprint],
        )?;
        Ok(self.conn.last_insert_rowid())
    }

    pub fn set_source_status(&mut self, source_id: i64, status: &str) -> Result<()> {
        self.conn.execute(
            "UPDATE sources SET status=?1 WHERE id=?2",
            params![status,source_id],
        )?;
        Ok(())
    }

    pub fn insert_batch(&mut self, source_id: i64, rows: &[(String,String,u64,String)]) -> Result<(u64,u64)> {
        let tx = self.conn.transaction_with_behavior(TransactionBehavior::Immediate)?;
        let mut inserted = 0;
        let mut duplicates = 0;
        {
            let mut stmt = tx.prepare_cached(
                "INSERT OR IGNORE INTO records(source_id,value,raw_value,record_no,field_name)
                 VALUES(?1,?2,?3,?4,?5)"
            )?;
            for (value, raw, record_no, field) in rows {
                let record_no = i64::try_from(*record_no)
                    .context("record number exceeds SQLite INTEGER range")?;
                let changed = stmt.execute(params![source_id,value,raw,record_no,field])?;
                if changed == 1 { inserted += 1 } else { duplicates += 1 }
            }
        }
        let last = rows.last().map(|r| r.2).unwrap_or(0);
        let last = i64::try_from(last).context("checkpoint record number exceeds SQLite INTEGER range")?;
        let inserted_i64 = i64::try_from(inserted).context("insert count exceeds SQLite INTEGER range")?;
        tx.execute(
            "INSERT INTO checkpoints(source_id,record_no,byte_offset) VALUES(?1,?2,0)
             ON CONFLICT(source_id) DO UPDATE SET record_no=excluded.record_no",
            params![source_id,last]
        )?;
        tx.execute("UPDATE sources SET record_count=record_count+?1 WHERE id=?2",
                   params![inserted_i64,source_id])?;
        tx.commit()?;
        Ok((inserted,duplicates))
    }

    pub fn add_error(&mut self, source_id: i64, record_no: u64, message: &str) -> Result<()> {
        let record_no = i64::try_from(record_no).context("error record number exceeds SQLite INTEGER range")?;
        self.conn.execute(
            "INSERT OR IGNORE INTO import_errors(source_id,record_no,message) VALUES(?1,?2,?3)",
            params![source_id,record_no,&message.chars().take(500).collect::<String>()]
        )?;
        Ok(())
    }

    pub fn sources(&self) -> Result<Vec<SourceInfo>> {
        let mut stmt = self.conn.prepare("SELECT id,name,path,created_at,record_count,status FROM sources ORDER BY id DESC")?;
        let rows = stmt.query_map([], |r| Ok(SourceInfo {
            id: r.get(0)?,
            name: r.get(1)?,
            path: r.get(2)?,
            created_at: r.get(3)?,
            record_count: r.get(4)?,
            status: r.get(5)?,
        }))?;
        Ok(rows.collect::<rusqlite::Result<Vec<_>>>()?)
    }

    pub fn source_exists(&self, id: i64) -> Result<bool> {
        Ok(self.conn.query_row("SELECT 1 FROM sources WHERE id=?1", [id], |_| Ok(())).optional()?.is_some())
    }

    /// Persist the start of a user-visible operation in the local database.
    pub fn start_operation(&self, kind: &str, details: &str) -> Result<i64> {
        self.conn.execute(
            "INSERT INTO operation_journal(kind,details,status) VALUES(?1,?2,'running')",
            params![kind, details.chars().take(1000).collect::<String>()],
        )?;
        Ok(self.conn.last_insert_rowid())
    }

    /// Finalize a journal entry. Status is one of completed, cancelled, or failed.
    pub fn finish_operation(
        &self,
        operation_id: i64,
        status: &str,
        result_count: Option<u64>,
        error: Option<&str>,
    ) -> Result<()> {
        let count = result_count.map(i64::try_from).transpose()
            .context("operation result count exceeds SQLite INTEGER range")?;
        self.conn.execute(
            "UPDATE operation_journal
             SET status=?1, finished_at=strftime('%Y-%m-%d %H:%M:%f','now'), result_count=?2, error=?3
             WHERE id=?4",
            params![status, count, error.map(|value| value.chars().take(1000).collect::<String>()), operation_id],
        )?;
        Ok(())
    }

    /// Return recent operation history as structured rows, newest first.
    pub fn recent_operations(&self, limit: u32) -> Result<Vec<OperationEntry>> {
        let mut stmt = self.conn.prepare(
            "SELECT id,kind,details,status,started_at,finished_at,result_count,error,
                    CASE WHEN finished_at IS NULL THEN NULL
                         ELSE MAX(0,(julianday(finished_at)-julianday(started_at))*86400000) END
             FROM operation_journal ORDER BY id DESC LIMIT ?1"
        )?;
        let rows = stmt.query_map([limit.min(1000)], |row| {
            Ok(OperationEntry {
                id: row.get(0)?,
                kind: row.get(1)?,
                details: row.get(2)?,
                status: row.get(3)?,
                started_at: row.get(4)?,
                finished_at: row.get(5)?,
                result_count: row.get(6)?,
                error: row.get(7)?,
                duration_ms: row.get(8)?,
            })
        })?;
        Ok(rows.collect::<rusqlite::Result<Vec<_>>>()?)
    }

    /// Prevent result exports from truncating any file already registered as an input source.
    pub fn is_source_path(&self, path: &Path) -> Result<bool> {
        let target = normalized_path_key(path);
        let mut stmt = self.conn.prepare("SELECT path FROM sources")?;
        let rows = stmt.query_map([], |row| row.get::<_, String>(0))?;
        for source_path in rows {
            let source_path = source_path?;
            if normalized_path_key(Path::new(source_path.as_str())) == target {
                return Ok(true);
            }
        }
        Ok(false)
    }

    pub fn recent_errors(&self, limit: usize) -> Result<Vec<ImportErrorEntry>> {
        let mut stmt = self.conn.prepare(
            "SELECT s.name,e.record_no,e.message FROM import_errors e
             JOIN sources s ON s.id=e.source_id ORDER BY e.id DESC LIMIT ?1"
        )?;
        let limit = i64::try_from(limit).unwrap_or(i64::MAX);
        let rows = stmt.query_map([limit], |row| Ok(ImportErrorEntry {
            source_name: row.get(0)?,
            record_no: row.get(1)?,
            message: row.get(2)?,
        }))?;
        Ok(rows.collect::<rusqlite::Result<Vec<_>>>()?)
    }

    pub fn optimize(&self) -> Result<()> {
        self.conn.execute_batch("PRAGMA optimize;")?;
        Ok(())
    }

    #[doc(hidden)]
    pub fn add_one_for_test(&mut self, source_id:i64, value:&str, no:u64) -> Result<()> {
        let norm = normalize_value(value)
            .ok_or_else(|| anyhow::anyhow!("invalid fixture value"))?;
        self.insert_batch(source_id, &[(norm,value.to_string(),no,"test".into())])?;
        Ok(())
    }
}


#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn operation_journal_persists_start_and_completion() {
        let dir = tempfile::tempdir().unwrap();
        let db = Database::open(&dir.path().join("snapshot.sqlite")).unwrap();
        let id = db.start_operation("multi-source", "sources=1,2,3").unwrap();
        db.finish_operation(id, "completed", Some(42), None).unwrap();
        let entries = db.recent_operations(10).unwrap();
        assert_eq!(entries.len(), 1);
        assert_eq!(entries[0].kind, "multi-source");
        assert_eq!(entries[0].status, "completed");
        assert_eq!(entries[0].result_count, Some(42));
        assert_eq!(entries[0].details, "sources=1,2,3");
        assert!(entries[0].finished_at.is_some());
        assert!(entries[0].duration_ms.is_some());
    }

    #[test]
    fn legacy_pending_sources_are_backfilled_without_overwriting_paused_state() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("legacy.sqlite");
        {
            let mut db = Database::open(&path).unwrap();
            let completed = db.create_source("legacy completed", "D:\\legacy-completed.txt").unwrap();
            db.add_one_for_test(completed, "1BoatSLRHtKNngkdXEeobR76b53LETtpyT", 1).unwrap();
            let empty = db.create_source("legacy empty", "D:\\legacy-empty.txt").unwrap();
            let paused = db.create_source("legacy paused", "D:\\legacy-paused.txt").unwrap();
            db.add_one_for_test(paused, "3J98t1WpEZ73CNmQviecrnyiWrnqRhWNLy", 1).unwrap();
            db.set_source_status(paused, "paused").unwrap();
            db.conn.execute("UPDATE sources SET status='pending' WHERE id IN (?1,?2)", params![completed,empty]).unwrap();
            db.conn.execute_batch("PRAGMA user_version=4;").unwrap();
        }
        let db = Database::open(&path).unwrap();
        let sources = db.sources().unwrap();
        let status = |name: &str| sources.iter().find(|source| source.name == name).unwrap().status.as_str();
        assert_eq!(status("legacy completed"), "completed");
        assert_eq!(status("legacy empty"), "pending");
        assert_eq!(status("legacy paused"), "paused");
    }

    #[test]
    fn deleting_source_cascades_indexed_rows_and_rejects_running_source() {
        let dir = tempfile::tempdir().unwrap();
        let mut db = Database::open(&dir.path().join("snapshot.sqlite")).unwrap();
        let source = db.create_source("deletable", "D:\\deletable.txt").unwrap();
        db.add_one_for_test(source, "1BoatSLRHtKNngkdXEeobR76b53LETtpyT", 1).unwrap();
        db.set_source_status(source, "completed").unwrap();
        db.delete_source(source).unwrap();
        assert!(!db.source_exists(source).unwrap());
        let remaining: i64 = db.conn.query_row("SELECT COUNT(*) FROM records WHERE source_id=?1", [source], |row| row.get(0)).unwrap();
        assert_eq!(remaining, 0);

        let running = db.create_source("active", "D:\\active.txt").unwrap();
        let error = db.delete_source(running).unwrap_err();
        assert!(error.to_string().contains("во время импорта"));
        assert!(db.source_exists(running).unwrap());
    }

    #[test]
    fn source_listing_includes_original_path_and_registration_time() {
        let dir = tempfile::tempdir().unwrap();
        let mut db = Database::open(&dir.path().join("snapshot.sqlite")).unwrap();
        let source_path = "D:\\datasets\\addresses.csv";
        db.create_source("path fixture", source_path).unwrap();
        let source = db.sources().unwrap().remove(0);
        assert_eq!(source.path, source_path);
        assert!(!source.created_at.is_empty());
    }

    #[test]
    fn source_listing_preserves_import_lifecycle_status() {
        let dir = tempfile::tempdir().unwrap();
        let mut db = Database::open(&dir.path().join("snapshot.sqlite")).unwrap();
        let id = db.create_source("lifecycle fixture", "D:\\data\\fixture.txt").unwrap();

        let initial = db.sources().unwrap();
        assert_eq!(initial[0].status, "running");

        db.set_source_status(id, "paused").unwrap();
        let paused = db.sources().unwrap();
        assert_eq!(paused[0].status, "paused");

        db.set_source_status(id, "completed").unwrap();
        let completed = db.sources().unwrap();
        assert_eq!(completed[0].status, "completed");
    }

    #[test]
    fn recent_import_errors_keep_source_and_record_provenance() {
        let dir = tempfile::tempdir().unwrap();
        let mut db = Database::open(&dir.path().join("snapshot.sqlite")).unwrap();
        let id = db.create_source("error fixture", "D:\\data\\errors.txt").unwrap();
        db.add_error(id, 17, "invalid address checksum").unwrap();

        let errors = db.recent_errors(10).unwrap();
        assert_eq!(errors.len(), 1);
        assert_eq!(errors[0].source_name, "error fixture");
        assert_eq!(errors[0].record_no, 17);
        assert_eq!(errors[0].message, "invalid address checksum");
    }

    #[test]
    fn identical_content_in_different_folders_remains_two_sources() {
        let dir = tempfile::tempdir().unwrap();
        let db_path = dir.path().join("snapshot.sqlite");
        let mut db = Database::open(&db_path).unwrap();
        let first = db.create_source_fingerprinted(
            "first", "D:\\data\\first.txt", Some("same-sha256")
        ).unwrap();
        let copy = db.create_source_fingerprinted(
            "copy", "D:\\data\\copy.txt", Some("same-sha256")
        ).unwrap();
        assert_ne!(first, copy);
        assert_eq!(db.sources().unwrap().len(), 2);
    }

    #[test]
    fn interrupted_source_can_be_reopened_for_idempotent_replay() {
        let dir = tempfile::tempdir().unwrap();
        let db_path = dir.path().join("snapshot.sqlite");
        let mut db = Database::open(&db_path).unwrap();
        let source = dir.path().join("addresses.txt");
        let path = source.to_string_lossy().to_string();
        let first = db.create_source_fingerprinted("source", &path, Some("stable-hash")).unwrap();
        db.add_one_for_test(first, "1BoatSLRHtKNngkdXEeobR76b53LETtpyT", 1).unwrap();
        db.set_source_status(first, "paused").unwrap();

        let resumed = db.create_source_fingerprinted("source", &path, Some("stable-hash")).unwrap();
        assert_eq!(first, resumed);
        db.add_one_for_test(resumed, "1BoatSLRHtKNngkdXEeobR76b53LETtpyT", 1).unwrap();
        assert_eq!(db.sources().unwrap()[0].record_count, 1);
    }

    #[test]
    fn duplicate_source_path_is_rejected() {
        let dir = tempfile::tempdir().unwrap();
        let db_path = dir.path().join("snapshot.sqlite");
        let input_path = dir.path().join("addresses.txt");
        std::fs::write(&input_path, "fixture").unwrap();
        let canonical = std::fs::canonicalize(&input_path).unwrap();
        let path = canonical.to_string_lossy().to_string();
        let alias = input_path.parent().unwrap().join(".").join("addresses.txt");
        let alias = alias.to_string_lossy().to_string();
        let mut db = Database::open(&db_path).unwrap();
        db.create_source("first", &path).unwrap();
        let error = db.create_source("second", &alias).unwrap_err();
        assert!(error.to_string().contains("уже зарегистрирован"));
        assert_eq!(db.sources().unwrap().len(), 1);
    }
}
