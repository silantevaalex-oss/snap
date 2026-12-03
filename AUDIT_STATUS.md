# Snapshot 2.0 — implementation audit

Audit date: 2026-12-03  
Branch: `snapshot-2.0-hardening`

This document distinguishes code that exists from code that has actually been verified. A GitHub commit is not proof of a successful Windows build.

## Implemented in source

- Rust desktop application using eframe/egui 0.38 API.
- SQLite operational database with WAL, prepared batch inserts, indexes, source records, import error journal and per-source deduplication.
- Exact matching through SQLite joins; CSV, JSONL and TXT exports stream rows to the output file.
- Whitelisted discovery of the five configured filenames in `D:\baza`; discovery does not start imports.
- GZIP signature probing and multi-member GZIP decompression.
- Sample diagnostics for JSONL, CSV/TSV, HEX, TXT; BIN and BLF are reported as unverified.
- JSONL/CSV address extraction is restricted to `address`, `legacy`, `legacy_uncompressed`, `nested_segwit`, `native_segwit`. Metadata, `value`, `local_id`, private-key and WIF fields are excluded from the address index.
- Bitcoin address parsing delegates Base58Check, Bech32 and Bech32m validation to the `bitcoin` crate. Opaque 20-byte HEX values are namespaced as `opaque20:`.
- TXT imports accept only P2PKH address prefixes and valid address checksums.
- Unverified BIN imports are now rejected rather than treating arbitrary 20-byte chunks as meaningful records. BLF remains unsupported.
- Import runs on a background thread; byte progress, record counters, read speed, read ETA and cooperative cancellation are present.
- Oversized line input is bounded to 8 MiB for line-based TXT/HEX/JSONL readers.
- Pre-import free-space check and configurable data directory are present. Default database and export paths use `D:\SnapshotData`.
- Build wrapper now streams compiler output to the terminal and `dist\\build-log.txt` concurrently, preserves the child exit code, pauses on success/failure, checks the MSVC host and initializes Visual Studio Build Tools including Preview/Insiders.

## Corrected after the user's Windows compiler report

- Migrated the app implementation from removed `eframe::App::update` to `eframe::App::ui`.
- Replaced removed `TopBottomPanel` and `SidePanel` calls with `egui::Panel`; central content uses the new Ui-based API.
- Fixed iteration over rusqlite `MappedRows` in the match preview.
- Fixed display formatting of `Address<NetworkUnchecked>` by converting it to the checked display type after parsing.
- Added BIP173/BIP350 regression vectors and a test that unverified BIN imports are rejected.
- Added handling for a disconnected/panicked import worker and made settings persistence errors visible.
- Fixed the `E0382` Windows release-test compile failure in `SnapshotApp::new` by cloning `data_dir` into the struct before deriving the initial export path.

## Still incomplete or not verified

### Import recovery and idempotency
- Durable crash recovery/resume is **not implemented**. The current checkpoint table records a logical record number but the importer does not recover or replay an interrupted operation.
- Cancellation and fatal import errors delete the partial source; this is rollback, not resume.
- Re-importing the same file can create another source. There is no stable source fingerprint/idempotency key.
- Free-space is checked before import only; there is no continuous disk-space guard during import.
- CSV records do not yet have an explicit application-level maximum record/field size.
- Invalid UTF-8, truncated GZIP, concatenated GZIP, empty input and large-file boundary cases need a complete regression suite.

### Resource control and responsiveness
- User-configurable RAM/CPU caps and worker count are not implemented.
- The import parser is a single background worker with bounded batch size; there is no complete bounded multi-stage reader/parser/writer pipeline.
- Matching and exports still execute from the UI thread and may block on very large result sets.
- RAM/CPU, decompression, normalization and SQLite write rates are not separately measured.
- ETA currently estimates physical input reading only, not total import completion.

### Diagnostics and formats
- Diagnostic confidence describes the sample only; it is not a certification of the full file.
- Character-set profiling, record-length distributions, full-schema confirmation and file fingerprints are incomplete.
- BLF is intentionally unsupported pending a real format specification.
- BIN is intentionally unsupported pending a verified record structure.
- Blockchair TSV is only accepted when an approved address header is present; no balance interpretation is implemented.

### Results and operations
- Safe per-record metadata such as `local_id` is not retained or shown in match results.
- Operation lifecycle records (started/running/cancelled/failed/completed) are not fully implemented.
- Match filters, multi-source comparison, result sorting and background export are incomplete.
- Error logging exists, but complete operation audit logs and structured rejection reasons are not yet complete.

### Build and release
- `Cargo.lock` is not committed to this branch. The Windows build now validates the manifest/lock pair with `cargo metadata --locked` and regenerates the lock only when missing or stale; the resulting local lock is included in the source ZIP. Commit the generated lock from a Git checkout to make dependency resolution reproducible across machines.
- The vendor/offline bundle is not generated until `prepare_offline.bat` is run on an internet-connected machine.
- The updated code has **not yet been rebuilt or tested on the user's Windows machine**.
- No verified EXE, portable ZIP, source ZIP, test report or SHA256 manifest has been produced for this corrected revision.
- No target-laptop benchmark has been run.

## Current release decision

**Not release-ready.** The Windows build errors reported by the user have been addressed in source, but the next Windows build is required to reveal any additional compiler or test failures. Do not treat this branch as production-ready until the remaining items above are implemented and the Windows build/test/launch checks pass.

## Full repository static audit (2026-12-04)

The complete tracked tree on `snapshot-2.0-hardening` was enumerated (26 files): Cargo manifest/toolchain, all Rust modules, both test files, Windows batch/PowerShell scripts, README/spec/changelog/license and ignore attributes. The following source-level corrections were committed during this pass:

- Mandatory pre-import inspection now rejects unsupported formats, invalid/missing GZIP signatures and samples without validated address/opaque20 values.
- CSV/TSV delimiter diagnostics now follow the same extension rule as the importer; UTF-8 BOM is handled in CSV headers and the first JSONL record.
- Diagnostic sampling is bounded to 8 MiB (matching the 8 MiB line cap) and drops a partial trailing line when the sample is truncated.
- Malformed delimited sample rows count as invalid; invalid UTF-8 text records are rejected and logged.
- Import record counters now count malformed/oversized non-empty records consistently across TXT/HEX/JSONL/CSV/TSV.
- SQLite deduplication migration is transactional; redundant source/value index creation was removed; integer conversions to SQLite's signed INTEGER range are checked.
- Exact-match queries no longer request redundant DISTINCT work because the per-source unique index guarantees one value per source.
- UI validates distinct existing source IDs and export paths; missing export directories are created.
- Post-import SQLite optimization is now best-effort: a maintenance warning cannot misreport already committed source data as a failed import.
- CSV/TSV readers now reject inconsistent record widths rather than silently accepting short/long rows.
- Diagnostics now report UTF-8 validity and use the same extension-to-parser mapping as the importer; unknown extensions cannot be content-guessed into a supported format.
- Input paths are canonicalized before format detection/import. Exports use create-new semantics, refuse existing paths, protect all registered input files and remove partial output files if a write fails.
- Switching data directories clears stale source, match, journal and monitoring state.
- Direct export functions now use create-new files and a cleanup guard, preventing overwrite races and deleting partial outputs on write failure. The UI additionally refuses existing paths and registered input files.
- Removed unused direct dependencies `hex` and `thiserror` from Cargo.toml.
- Production Rust modules were statically scanned for `.unwrap()`, `.expect()`, `panic!`, `todo!` and `unimplemented!`: none remain in non-test code. The test fixture helper now returns an error instead of panicking.
- Repaired LICENSE: the previous file contained a literal ellipsis in place of the MIT permission grant; the complete standard MIT grant is now present.
- Live build output is no longer printed twice. Offline preparation uses the same live terminal/log runner and now checks locked dependency metadata, runs release tests offline and builds offline.
- The PowerShell preflight now executes the actual live runner against a temporary BAT that emits both stdout and stderr and exits with code 7; it checks the log and returned exit code.

### Remaining blocking findings

- `Cargo.lock` is still absent from the tracked branch. The scripts generate it locally; this is not yet a reproducible committed dependency graph.
- The PowerShell regression test has not been executed in this environment. The Rust formatter, compiler and test runner are also unavailable here; no source-level patch is claimed as compiled.
- Windows x64 `cargo fmt`, release tests, release build, EXE launch, archive contents and checksums remain unverified.
- CSV/TSV records and fields still lack a strict application-level maximum size. The 8 MiB cap currently applies to line-based TXT/HEX/JSONL only.
- SQLite uses `temp_store=MEMORY`; large temporary query structures may increase RAM usage. The exact-match queries were simplified to avoid unnecessary DISTINCT structures, but resource behavior still needs measurement.
- Matching and exports still run synchronously from the UI thread and can freeze the window on large datasets.
- Durable resume is not implemented. The checkpoint table stores logical record numbers with byte offset zero; there is no recovery/replay path. Cancellation/fatal errors roll back the source.
- There is no source fingerprint/idempotency key, continuous disk-space guard, configurable CPU/RAM cap, full operation lifecycle journal, or benchmark suite.
- Diagnostics are sample-based, not a complete schema/encoding certification. Character-set profiling and full-file validation are incomplete.
- The offline preparation script now tests and builds after vendoring, but it has not been run on Windows and the offline bundle is not committed.

**Release decision remains: NOT RELEASE-READY.** The static audit found and corrected several real defects, but it cannot replace the Windows compile/test/launch cycle. Do not merge this branch or mark it released until all blocking findings are closed and verified.

## Build-script regression audit (2026-12-04)

- `scripts/build-live.ps1` normalizes Windows PowerShell 5.1 native stderr records to ordinary text, streams output to the console and log, and returns the child `cmd.exe` exit code.
- The preflight runs the actual live runner against a temporary BAT emitting stdout and stderr and returning exit code 7; the test verifies both log contents and the propagated exit code. This regression test is committed but has not been executed in this environment.
- `build.bat` no longer replays the entire build log after live streaming, avoiding a second duplicate copy of all compiler output.
- `prepare_offline.bat` uses the same live runner; after vendoring it runs locked offline metadata validation, formatting, release tests and a release build.
- Release test/build commands use `--locked`; vendor generation also uses the lockfile.
- Static inspection of the updated scripts was performed from the committed contents. PowerShell runtime, Cargo, rustfmt and Rust compiler execution remain unavailable in this environment.
- No claim is made that the PowerShell regression test, Windows Rust tests, release build, EXE launch or package checks have passed.


## Cargo lockfile recovery (2026-12-04)

- The user's Windows log showed that `cargo test --release --locked` refused to update an existing but stale `Cargo.lock`.
- `build.bat` now probes `cargo metadata --locked` before compilation. If the lock is absent or inconsistent with `Cargo.toml`, it regenerates the lock (offline when the vendor configuration is active), then validates it again under `--locked` before formatting/tests/build.
- The committed branch still does not contain `Cargo.lock`; the generated lock is local to the user's checkout and included in the source archive. A real Git checkout can commit it to pin the dependency graph.
- This is a script-level correction; Windows execution after this change is still required.


## Responsiveness and bounded-input hardening (2026-12-04)

Committed to the working branch after the user's Windows runtime report:

- Startup SQLite open/migration and known-source discovery now run on a worker; the window can render while startup is in progress.
- Mandatory import diagnostics now run in the import worker rather than synchronously in the UI event handler. The separate synchronous diagnostic button was removed.
- Exact-match count and preview now run in a worker and report results back through a bounded channel.
- CSV/TSV import and diagnostic readers enforce an 8 MiB maximum record size.
- SQLite temporary query storage changed from MEMORY to FILE to avoid unbounded in-memory temporary sort structures.
- CSV import, matching, export and data-directory switching are guarded against overlapping operations that would compete for the same database.

### Still not complete / not verified

- Result export is now off the UI thread, but matching/export cancellation and durable operation recovery are not implemented.
- Import completion still reopens SQLite and refreshes the source list from the UI thread; this should be moved into the worker result path.
- The import implementation remains a single sequential reader/parser/writer worker, not the full bounded multi-stage pipeline required by the specification.
- Durable replay/resume, source fingerprint/idempotency, continuous free-space guard, CPU/RAM caps, complete operation journal, full result filtering/sorting and safe metadata propagation remain open.
- The visual UX redesign is not complete; the existing egui page structure still needs a coherent Windows-native workflow and a focused runtime usability pass.
- Rust formatting, compile, unit/integration tests, Windows launch, minimize/restore interaction and large-file performance have not been run for these latest commits. Do not treat this branch as release-ready.


## Дополнительные изменения после предыдущего аудита

- Импортный worker теперь возвращает открытое SQLite-соединение в UI-поток по каналу результата; UI больше не выполняет повторное открытие БД после штатного завершения импорта.
- Добавлена защита от повторной регистрации того же канонического пути входного файла как второго источника.
- Добавлен unit-тест на отказ повторной регистрации одного пути.
- Проверена статически передача результата импорта и владение соединением; реальная компиляция не выполнялась.
- Остаточные блокирующие задачи: потоковый многоканальный pipeline, durable resume после перезапуска, fingerprint источника, полная resource governance, пагинация/фильтры результатов, финальная переработка UX, Cargo.lock/vendor bundle, полный benchmark и Windows smoke test.
- Статус остаётся **UNVERIFIED** до успешной локальной Windows x64 сборки и выполнения тестов.

- Экран сопоставления дополнен прямым назначением источников A/B из списка; пользователю больше не требуется вручную переписывать ID.

- Основное окно получило единый тёмный стиль и более компактные интервалы/отступы; это изменение исходников, не подтверждённое визуальным smoke test.
