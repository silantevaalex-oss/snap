# Snapshot 2.0 — implementation and release audit

Audit date: 2026-12-06  
Working branch: `snapshot-2.0-hardening`  
Release status: **DEVELOPMENT BUILD / LATEST REVISION AWAITING CI / NOT PRODUCTION-READY**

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
- Import parsing and SQLite writes run as separate stages connected by a configurable bounded queue; the fixed topology uses one parser and one SQLite writer. Batch rows and queue depth are configurable.
- Every input is fingerprinted with streaming SHA-256 before import. Identical content at a different path is rejected; interrupted imports on the original path can be replayed idempotently.
- Committed import batches survive cancellation, parser errors and process crashes. A retry replays from byte zero (including GZIP); SQLite uniqueness prevents duplicate records and duplicate error-journal entries.
- Import writer checks free space on the database volume before every batch and pauses below the configurable 256–8,192 MiB reserve.
- SQLite WAL, prepared inserts, foreign keys, source-scoped unique index and file-backed temporary storage.
- GZIP signature checks and multi-member GZIP decompression.
- Address extraction is restricted to approved address fields. Metadata, private-key and WIF fields are excluded.
- Bitcoin address validation uses the bitcoin crate. Opaque 20-byte HEX is namespaced as opaque20, not labelled HASH160.
- TXT accepts standard Bitcoin addresses (Legacy/Base58Check, SegWit and Taproot) only after checksum and encoding validation.
- Unknown BIN/BLF formats are rejected rather than guessed.
- Duplicate source imports are rejected using normalized, canonicalized paths; regression test covers equivalent path spellings.
- Pre-import disk-space estimate, configurable data directory, import progress, counters, read speed and cancellation control.
- Settings persists target RAM budget (32–256 MiB, used to scale batch rows), batch size, queue depth, CPU throttle and disk reserve. RAM is an estimated application buffer target, not a hard process-memory quota; CPU is cooperatively throttled, not OS-enforced.
- Results page supports 100-row pagination, substring search, address-field filtering and ascending/descending sorting. Each row carries both source IDs, field names, record numbers and original imported address values; CSV/JSONL export includes this provenance.\n- Multi-source engine supports exact values shared by at least two selected sources, retains all provenance hits, and streams CSV/JSONL/TXT exports. UI provides 100-row pagination, substring filtering and ascending/descending sorting.
- Multi-source index warmup runs in a background worker, reports row progress, caps the scan at 5,000,000 rows per source and supports cooperative cancellation. Source selection, import and data-directory changes are blocked while it runs; tests cover row limits, progress and cancellation.\n- Multi-source engine includes bounded parallel anchor-vs-many and all-unordered-pairs count APIs (up to 200 selected sources, worker pool capped at four). The all-pairs UI result table is paginated at 100 rows per page.
- Terminal matching self-test is available as `snapshot.exe --test-matching` (also `TEST_MATCHING.bat`). It creates an isolated temporary SQLite database and exercises real pairwise exact matching, multi-source matching, provenance metadata and source-order invariance; it never touches the production database. Windows CI invokes the same executable self-test after release compilation. The new path is implemented but remains unverified until the updated CI run passes.

## Incomplete requirements

### Import and recovery
- The parser is one worker rather than a separate reader + multi-parser + normalizer topology; this is deliberate to cap concurrency on a laptop. SQLite writes run in a separate worker through a bounded queue.
- Recovery replays from byte zero rather than seeking to the last checkpoint. GZIP must be decompressed and parsed again; committed rows are idempotent.
- RAM control is a target estimate used to cap batch rows, not a hard OS process memory limit. CPU throttle is cooperative and approximate; there is no adaptive controller or OS CPU quota.

### Results and operations
- Result filters cover address substring and imported address field; local_id is not retained as a separate indexed metadata column.\n- Multi-source comparison, pagination/filtering/sorting and all-pairs count table are available in the UI. The all-pairs result table is paginated at 100 rows per page (up to 19,900 pairs).
- Exports always include the full exact-match set for the selected pair, not only the currently filtered page/search view.
- Match and export work in background threads, but there is no cancellation/progress channel for those operations.
- Operation lifecycle entries are persisted for matching tasks; the Journal page can show recent operations or recent import errors. Rich filtering and structured detail views remain incomplete.
- Diagnostic confidence is sample-based, not a full-file schema certification.
- BLF and BIN remain unsupported until their real record formats are verified. Blockchair files are not assigned balance semantics.

### Build and delivery
- Cargo.lock is tracked in the repository. CI validates it with locked commands and never mutates or pushes repository contents.
- Vendor/offline bundle is generated in Windows CI and uploaded as a short-lived artifact; prepare_offline.bat also creates dist/snapshot-offline-deps.zip locally after validating offline metadata, tests and release build.
- Reproducible benchmarks cover TXT/CSV/JSONL and unique HEX import, exact-match count/pagination, and import system load with sampled process peak RSS/CPU. CI runs 10,000-row smoke scenarios; target-laptop performance measurements remain outstanding.
- The current UI redesign and recent source changes must pass Windows CI and still require app runtime smoke tests. CI run 47350058246 passed formatting, whitespace, test compilation, all tests and strict Clippy, but its release build was cancelled when newer commits were pushed. The subsequent warmup implementation and tests require a fresh full CI run.
- Windows x64 CI EXE and offline dependency ZIP were produced for commit `426700645342ca470666b1730f022e95a15a26ce`; EXE SHA-256 matched the artifact manifest. These are development artifacts, not the final portable/source release package.

## Verification performed in this environment

- Reviewed the committed Rust source, importer, database, diagnostics, matching and build/package scripts.
- Performed source-level consistency checks while editing the UI and asynchronous operation flow.
- Cargo.lock is tracked in the repository. The current head's Windows CI verification is in progress; do not infer success until packaging and artifact upload complete.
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

## Matching workspace UX and cancellation patch (2026-12-05)
- Added an in-app matching self-test button. It runs the deterministic SQLite engine checks in an isolated temporary database and reports PASS/FAIL without modifying the user's data directory.
- Added a selected-source summary with source count, total indexed records, and number of unique pairs.
- Added explicit busy-state messaging for multi-source matching and all-pairs comparison.
- Added immediate SQLite query interruption for the multi-source page/count operation using rusqlite InterruptHandle; cancellation is surfaced as a stopped operation rather than a generic SQL error.
- Added visible progress denominator for all-pairs comparison before workers begin.
- Verification for commit 1774958466b4ec6c3716b64f95599fdc96758732 is pending Windows CI. Do not treat this patch as a verified release until formatting, tests, Clippy, release build, and the executable self-test all pass.

## Persistent matching operation journal
- Added a SQLite-backed `operation_journal` table, created idempotently for both new and existing databases.
- Multi-source result-page matching and all-pairs comparisons record start time, finish time, status (completed/cancelled/failed), selected source IDs, result count, and error details.
- Journal timestamps use millisecond precision; elapsed duration is calculated from persisted timestamps.
- The Journal page now displays persistent operation history and retains a separate action to view import errors.
- Added a database unit test covering operation creation, completion, result count, and details persistence.
- Current patch head: `7dda3b2e326fa0fad198165c64165b24e899e68e`. Windows CI is the verification gate; not a release until it passes.

## Interface polish patch (2026-12-05)
- Applied a consistent dark graphite/navy palette with restrained blue accents across the application theme.
- Increased spacing and control padding for readability while keeping the workspace compact.
- Reworked the left navigation into full-width active-state buttons with clearer contrast.
- Updated the top status area to distinguish database readiness from active work.
- Refined overview metrics into higher-contrast cards.
- Added a visible operation-in-progress banner at the top of the matching workspace so a busy screen explains why controls are temporarily disabled.
- This is a source change only; Windows CI and runtime visual review are still required. The exact final appearance must be checked on the target Windows laptop before release.


## Release pipeline consolidation (2026-12-06)

- Removed the duplicate `push` + `pull_request` workflow execution. Pull-request updates are the normal CI trigger; manual dispatch remains available.
- Removed the workflow's self-mutating Cargo.lock generation/commit/push step. Cargo.lock is tracked and all verification/build commands use `--locked`.
- CI now calls the same release packager used by the local Windows build after tests, strict Clippy, release compilation, matching self-test, benchmark smoke tests and dependency vendoring.
- The release artifact is a complete package: `snapshot.exe`, portable ZIP, source ZIP, offline dependency ZIP, test report and SHA-256 manifest. Retention is 30 days.
- The CI report explicitly marks graphical runtime checks on the target laptop as not performed. Passing CI is not a substitute for launching the GUI and testing real user data on Windows.
- Release remains **DEVELOPMENT BUILD / NOT PRODUCTION-READY** until the release gate above is completed, including target-laptop import/export, cancellation/restart and performance checks.


## Folder-based automatic comparison workflow (2026-12-06)

- Default reference folder: `D:\\baza`.
- Default candidate folder: `D:\\puzzle-lab-v3\\dist\\results`.
- Output folder: `D:\\puzzle-lab-v3\\dist\\results\\resuits`; excluded from recursive candidate discovery.
- Startup inventory reads only directory entries and metadata; no file content hashing, diagnostics, decompression or parsing occurs during UI startup.
- Normal workflow uses one action: **Сопоставить всё**. The manual import/diagnostic route is no longer in the primary navigation.
- During comparison, unchanged completed indexes are reused after streaming SHA-256 verification; new/changed files are indexed in a worker. GZIP is streamed.
- One combined CSV is generated with source filename and record provenance for both sides.
- Added tests for recursive inventory exclusion and cross-folder matching across multiple sources.
- Remaining target-machine gate: verify the exact Blockchair TSV header/encoding and a real large GZIP import against the user's files; measure first-run and repeat-run times on D:.
