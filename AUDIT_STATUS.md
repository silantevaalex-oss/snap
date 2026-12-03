# Snapshot 2.0 — implementation and release audit

Audit date: 2026-12-04  
Working branch: `snapshot-2.0-hardening`  
Release status: **NOT VERIFIED / NOT RELEASE-READY**

This file is the single current status record. A GitHub commit or static source review is not proof of compilation, runtime correctness, or performance.

## Implemented in the current source

- Native Rust desktop application using eframe/egui 0.38.
- Release packaging now stages the candidate EXE, source ZIP, portable ZIP and checksum manifest; the previous known-good EXE/archives are preserved until the new package has been assembled and checked.
- Source ZIP creation uses .NET ZipFile after staging the complete tree, including hidden .gitignore/.gitattributes files, and verifies required entries.
- Reworked desktop workflow: workspace sidebar, overview metrics, source table, guided import, source selectors, match results, monitoring, error journal and storage settings.
- Dark theme, desktop-first window size, compact navigation and explicit operation status.
- Startup database open and source discovery run asynchronously.
- Import format inspection is a separate asynchronous step. The user sees the sample report and must confirm import after a supported format is detected; approval is bound to the exact canonical file path inspected.
- Import worker receives the already-open SQLite connection and returns it to the UI; it does not reopen the database after starting.
- Exact-match count and preview run in a worker.
- CSV, JSONL and TXT export run in a worker and use create-new output semantics; existing files and registered input paths are protected.
- Import uses bounded line/CSV record sizes, batched SQLite writes, per-source deduplication and cooperative cancellation.
- Import parsing and SQLite writes now run as separate stages connected by a bounded queue (2 batches × 10,000 rows); the fixed topology uses one parser and one SQLite writer.
- Every input is fingerprinted with streaming SHA-256 before import. Identical content at a different path is rejected; interrupted imports on the original path can be replayed idempotently.
- Committed import batches survive cancellation, parser errors and process crashes. A retry replays from byte zero (including GZIP); SQLite uniqueness prevents duplicate records and duplicate error-journal entries.
- Import writer checks free space on the database volume before every batch and pauses below 256 MiB free space.
- SQLite WAL, prepared inserts, foreign keys, source-scoped unique index and file-backed temporary storage.
- GZIP signature checks and multi-member GZIP decompression.
- Address extraction is restricted to approved address fields. Metadata, private-key and WIF fields are excluded.
- Bitcoin address validation uses the bitcoin crate. Opaque 20-byte HEX is namespaced as opaque20, not labelled HASH160.
- TXT is restricted to valid Base58Check P2PKH values.
- Unknown BIN/BLF formats are rejected rather than guessed.
- Duplicate source imports are rejected using normalized, canonicalized paths; regression test covers equivalent path spellings.
- Pre-import disk-space estimate, configurable data directory, import progress, counters, read speed and cancellation control.

## Incomplete requirements

### Import and recovery
- The importer is still a sequential reader/parser/writer worker. The full bounded multi-stage reader → parser/normalizer → SQLite writer pipeline is not implemented.
- Durable crash recovery and resume are not implemented. The checkpoint table is not yet used to resume interrupted imports.
- Cancellation and fatal import errors roll back/delete the partial source; this is not resume.
- Source fingerprinting and content-based idempotency are not implemented.
- Free-space is checked before import only; there is no continuous disk-space guard.
- No configurable CPU/RAM/worker caps or adaptive batch controller.

### Results and operations
- Results currently show a bounded preview, not a paginated searchable result browser.
- No result filters, multi-source comparison, sort controls or safe metadata propagation such as local_id.
- Match and export work in background threads, but there is no cancellation/progress channel for those operations.
- Operation lifecycle journal (started/running/cancelled/failed/completed) is incomplete; the journal currently exposes import errors.
- Diagnostic confidence is sample-based, not a full-file schema certification.
- BLF and BIN remain unsupported until their real record formats are verified. Blockchair files are not assigned balance semantics.

### Build and delivery
- Cargo.lock is not committed to the branch; reproducible dependency resolution is therefore not yet pinned in source control.
- Vendor/offline dependency bundle is not committed.
- Reproducible benchmark targets now cover TXT/CSV/JSONL import, exact-match count and paginated result query, and import system load with sampled process peak RSS/CPU (`cargo bench --locked --bench import_bench`, `matching_bench`, `system_load_bench`). They are committed but have not yet passed CI or been measured on the target laptop.
- The current UI redesign and all recent source changes have not been compiled or run.
- No Windows x64 release EXE, portable ZIP, source ZIP, final TEST_REPORT or SHA256SUMS has been verified for this revision.

## Verification performed in this environment

- Reviewed the committed Rust source, importer, database, diagnostics, matching and build/package scripts.
- Performed source-level consistency checks while editing the UI and asynchronous operation flow.
- Confirmed this execution environment has no `rustc` or `cargo`; compilation, rustfmt and Rust tests could not be run here.
- No claim is made that the current source compiles, passes tests, launches correctly, survives minimize/restore, or meets performance targets.

## Release gate

Do not label this build production-ready until all incomplete blocking requirements are implemented and the following are verified on Windows 10/11 x64:

1. `cargo fmt --all -- --check`
2. Full release test suite
3. Release EXE build
4. App launch, navigation, minimize/restore and close/reopen smoke tests
5. Import tests on representative large CSV/TSV/JSONL/TXT/HEX and GZIP files
6. Exact-match correctness and all export formats
7. Cancellation, restart recovery and disk/resource-limit tests
8. Target-laptop benchmark and memory/CPU measurements
9. Portable/source archive contents and SHA256 verification

**Current decision: development build only.**
