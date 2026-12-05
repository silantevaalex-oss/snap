use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct ImportStats {
    pub source_id: i64,
    pub records_read: u64,
    pub records_inserted: u64,
    pub duplicates: u64,
    pub errors: u64,
    pub bytes_read: u64,
    pub bytes_total: u64,
    pub finished: bool,
    pub message: String,
}

#[derive(Debug, Clone)]
pub struct MatchRow {
    pub value: String,
    pub left_source: i64,
    pub right_source: i64,
    pub left_field: String,
    pub right_field: String,
    pub left_record_no: u64,
    pub right_record_no: u64,
    pub left_raw: String,
    pub right_raw: String,
}

#[derive(Debug, Clone)]
pub struct SourceInfo {
    pub id: i64,
    pub name: String,
    pub path: String,
    pub created_at: String,
    pub record_count: i64,
    pub status: String,
}

#[derive(Debug, Clone)]
pub struct MultiSourceHit {
    pub source_id: i64,
    pub source_name: String,
    pub field_name: String,
    pub record_no: u64,
    pub raw_value: String,
}
#[derive(Debug, Clone)]
pub struct MultiMatchRow {
    pub value: String,
    pub sources: Vec<MultiSourceHit>,
}
