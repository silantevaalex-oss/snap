# Snapshot 2.0

Snapshot is a Windows x64 desktop application for automatic exact matching between two local folders.

## Default workflow

- Reference datasets: `D:\\baza`.
- Candidate datasets: `D:\\puzzle-lab-v3\\dist\\results`.
- Combined match reports: `D:\\puzzle-lab-v3\\dist\\results\\resuits`.

Launch Snapshot and press **Сопоставить всё**. There is no manual file picker, per-file diagnostic gate, or separate import confirmation in the normal workflow.

At startup the application performs a fast folder inventory using directory entries and file metadata only. It does not hash, decompress, or parse large files while opening the UI. On comparison, new or changed files are indexed automatically in a background worker; unchanged files reuse their completed SQLite index. The generated `resuits` directory is excluded from candidate discovery so prior reports are never fed back as input.

The comparison is cross-folder: every indexed file under `D:\\baza` is compared against every indexed file under the candidate `results` folder. A single combined CSV report is written per run, with the matched address, reference filename/field/record and candidate filename/field/record. Existing reports are not overwritten.

Supported input formats: CSV, TSV, JSONL, NDJSON, TXT and HEX, optionally GZIP-compressed. For structured files, searchable address columns are `address`, `legacy`, `legacy_uncompressed`, `nested_segwit`, and `native_segwit`. `value`, private keys and WIF fields are never interpreted as addresses or exported.

## Processing and storage

- Rust desktop application using eframe/egui 0.38.
- SQLite local index, WAL mode, unique source/value index and batched writes.
- Streaming GZIP decompression; files are not expanded fully into RAM.
- Background indexing and matching; the UI remains responsive and shows current file/byte progress.
- Unchanged files are reused after a streaming SHA-256 fingerprint check. A changed file at the same path replaces its old index entry.
- Import failures are recorded as warnings and do not silently become successful matches.
- User cancellation is checked between files and within the streaming importer.
- Private-key/WIF columns are excluded from searchable address fields.

The SQLite database remains in the configured Snapshot data directory (default `D:\\SnapshotData`). It is an internal cache/index, not a manual import staging area. Do not delete the database while a comparison is running.

## Resource controls and known limits

The parser and SQLite writer use a bounded queue and configurable batch sizes. CPU/RAM controls are cooperative estimates, not operating-system hard limits. GZIP files are fingerprinted and then streamed for parsing; a first-time large dataset still requires a full read to build the local index. On subsequent runs, the index is reused, but the file is fingerprinted again to detect changes.

The matching self-test is available as `snapshot.exe --test-matching`. It validates the exact matching engine independently of real-world folder contents.

## Build on Windows 10/11 x64

Requirements:
- Rust stable MSVC toolchain for `x86_64-pc-windows-msvc`;
- Visual Studio Build Tools with **Desktop development with C++** and a Windows SDK;
- Windows x64.

Run `BUILD.bat`. The output is placed in `dist\\`. A prepared offline dependency bundle contains `Cargo.lock`, `vendor\\` and `.cargo\\config.toml`.

A successful CI run verifies formatting, tests, Clippy, release compilation, matching self-test, benchmark smoke tests and packaging. It does not replace launching the GUI and validating throughput with the actual datasets on the target laptop.
