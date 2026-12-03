use anyhow::{Context, Result};
use rusqlite::{params, Connection, OptionalExtension, TransactionBehavior};
use std::path::Path;

use crate::{model::SourceInfo, normalize::normalize_value};

pub struct Database {
    pub conn: Connection,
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
             PRAGMA temp_store=MEMORY;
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
               field_name TEXT NOT NULL DEFAULT '',
               UNIQUE(source_id, value, record_no)
             );
             CREATE INDEX IF NOT EXISTS idx_records_value ON records(value);
             CREATE INDEX IF NOT EXISTS idx_records_source_value ON records(source_id, value);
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
             );"
        )?;
        let schema_version: i64 = conn.query_row("PRAGMA user_version", [], |row| row.get(0))?;
        if schema_version < 2 {
            conn.execute_batch(
                "DELETE FROM records
                   WHERE id NOT IN (SELECT MIN(id) FROM records GROUP BY source_id, value);
                 CREATE UNIQUE INDEX IF NOT EXISTS uq_records_source_value ON records(source_id, value);
                 UPDATE sources SET record_count = (
                   SELECT COUNT(*) FROM records WHERE records.source_id = sources.id
                 );
                 PRAGMA user_version=2;"
            )?;
        }
        Ok(Self { conn })
    }

    pub fn delete_source(&mut self, source_id: i64) -> Result<()> {
        self.conn.execute("DELETE FROM sources WHERE id=?1", [source_id])?;
        Ok(())
    }

    pub fn create_source(&mut self, name: &str, path: &str) -> Result<i64> {
        self.conn.execute("INSERT INTO sources(name,path) VALUES(?1,?2)", params![name,path])?;
        Ok(self.conn.last_insert_rowid())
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
                let changed = stmt.execute(params![source_id,value,raw,*record_no as i64,field])?;
                if changed == 1 { inserted += 1 } else { duplicates += 1 }
            }
        }
        let last = rows.last().map(|r| r.2).unwrap_or(0);
        tx.execute(
            "INSERT INTO checkpoints(source_id,record_no,byte_offset) VALUES(?1,?2,0)
             ON CONFLICT(source_id) DO UPDATE SET record_no=excluded.record_no",
            params![source_id,last as i64]
        )?;
        tx.execute("UPDATE sources SET record_count=record_count+?1 WHERE id=?2",
                   params![inserted as i64,source_id])?;
        tx.commit()?;
        Ok((inserted,duplicates))
    }

    pub fn add_error(&mut self, source_id: i64, record_no: u64, message: &str) -> Result<()> {
        self.conn.execute(
            "INSERT INTO import_errors(source_id,record_no,message) VALUES(?1,?2,?3)",
            params![source_id,record_no as i64,&message.chars().take(500).collect::<String>()]
        )?;
        Ok(())
    }

    pub fn sources(&self) -> Result<Vec<SourceInfo>> {
        let mut stmt = self.conn.prepare("SELECT id,name,record_count FROM sources ORDER BY id DESC")?;
        let rows = stmt.query_map([], |r| Ok(SourceInfo{id:r.get(0)?,name:r.get(1)?,record_count:r.get(2)?}))?;
        Ok(rows.collect::<rusqlite::Result<Vec<_>>>()?)
    }

    pub fn source_exists(&self, id: i64) -> Result<bool> {
        Ok(self.conn.query_row("SELECT 1 FROM sources WHERE id=?1", [id], |_| Ok(())).optional()?.is_some())
    }

    pub fn recent_errors(&self, limit: usize) -> Result<Vec<(String, i64, String)>> {
        let mut stmt = self.conn.prepare(
            "SELECT s.name,e.record_no,e.message FROM import_errors e
             JOIN sources s ON s.id=e.source_id ORDER BY e.id DESC LIMIT ?1"
        )?;
        let rows = stmt.query_map([limit as i64], |r| Ok((r.get(0)?,r.get(1)?,r.get(2)?)))?;
        Ok(rows.collect::<rusqlite::Result<Vec<_>>>()?)
    }

    pub fn optimize(&self) -> Result<()> {
        self.conn.execute_batch("PRAGMA optimize;")?;
        Ok(())
    }

    pub fn add_one_for_test(&mut self, source_id:i64, value:&str, no:u64) -> Result<()> {
        let norm = normalize_value(value).unwrap();
        self.insert_batch(source_id, &[(norm,value.to_string(),no,"test".into())])?;
        Ok(())
    }
}
