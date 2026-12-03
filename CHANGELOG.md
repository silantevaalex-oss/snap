# Changelog

## 1.0.0 - initial clean implementation
- Created a new Rust project, independent of Sledopyt.
- Added streaming import for CSV, TSV, JSONL, TXT, 40-char HEX and fixed 20-byte BIN.
- Added gzip magic detection and streaming decompression.
- Added SQLite schema, WAL, batched inserts and exact indexed matching.
- Added compact seven-section desktop UI and CSV match export.
- Added correctness-focused tests.
