# Changelog

## 2.0.0 - hardening in progress
- Restricted JSONL and CSV/TSV indexing to explicit address fields only.
- Excluded `value`, `local_id`, private-key fields, and WIF fields from address indexing.
- Added regression tests for JSONL and CSV metadata/private-material exclusion.
- Open input files before creating source records, avoiding empty database sources on missing-file errors.
- Upgraded eframe and rusqlite and declared the previously missing `hex` dependency.
- Improved the Windows build script with toolchain checks, formatting/tests, and executable staging.
- Added a safe `D:\\baza` discovery list for the five approved filenames; discovery checks GZIP magic and never imports automatically.
- Disabled automatic selection of unverified BLF and BIN candidates.
- Rejected unknown file extensions instead of silently importing them as text.
- Added source-level rollback for fatal import failures and files with no approved address columns.
- Fixed GZIP detection so the two-byte signature is inspected without consuming the decoder header.
- Count physical input bytes consistently for compressed and uncompressed imports.
- Added a regression test ensuring unknown formats do not create source records.
- Rewrote README to distinguish implemented behavior from unfinished release requirements.

## 1.0.0 - initial implementation
- Created a Rust desktop application with seven navigation sections.
- Added streaming import for CSV, TSV, JSONL, TXT, 40-character HEX and fixed 20-byte BIN.
- Added gzip magic detection and streaming decompression.
- Added SQLite WAL, batched writes, exact indexed matching, and CSV export.
- Added initial correctness tests.


## Unreleased — address validation hardening

- Validate Base58Check and SegWit checksums before indexing Bitcoin address fields.
- Restrict TXT line imports to checksum-valid P2PKH address prefixes.
- Store opaque 20-byte hex values under an `opaque20:` namespace so they cannot collide with Bitcoin addresses.
- Disable auto-discovery selection for HEX, TXT and Blockchair candidates until source-specific diagnostics are complete.
- Replace fake address test fixtures with checksum-valid Bitcoin addresses.

- Added bounded pre-import diagnostics for JSONL, CSV/TSV, TXT, HEX, BIN and BLF candidates, including gzip sample inspection and real header reporting.
- Added per-source exact-value deduplication migration and record-count repair.
- Added match preview and streaming CSV/JSONL/TXT exports.
- Added a recent import-error journal view.
- Reject GZIP-labelled files without the GZIP magic signature.

- Added periodic live import progress snapshots (physical bytes, totals, records, inserts, duplicates and errors).
- Added cooperative cancellation; incomplete source data is rolled back on cancellation.
- Added a persistent in-app data-directory selector with environment-variable override.
- Added stable Rust toolchain channel configuration.

- Added bounded line reading with an 8 MiB cap that drains oversized lines without unbounded allocation.
- Added a free-space preflight for the selected data volume.
- Added a Windows stable toolchain file and included it in the source archive.


## Build and audit corrections

- Migrated the GUI to the eframe/egui 0.38 `App::ui` and Ui-based panel APIs.
- Fixed rusqlite match-preview row iteration and Bitcoin address display formatting.
- Disabled unverified BIN imports; added Bech32/Bech32m regression vectors.
- Added sample confidence/truncation diagnostics, worker-disconnect handling, and persistent build logs with a terminal pause.
- Added `AUDIT_STATUS.md`; crash-resume, full resource governance, benchmarks and Windows verification remain outstanding.

## Full source audit corrections

- Made pre-import diagnostics mandatory; direct import can no longer bypass file-format/sample validation.
- Aligned CSV/TSV diagnostics with the actual filename delimiter rule, recognized UTF-8 BOM headers/JSONL, rejected false `.gz` signatures and stopped classifying incomplete trailing sample lines.
- Increased the bounded diagnostic sample to 8 MiB to match the line-reader limit.
- Made TXT/HEX/JSONL record counters include malformed and oversized non-empty records; invalid UTF-8 text lines are recorded and skipped.
- Added regression fixtures for CSV/JSONL BOM, invalid UTF-8 counters, invalid GZIP signatures and TSV delimiter handling.
- Removed redundant SQLite indexes, made the deduplication migration transactional and checked u64-to-SQLite integer conversions.
- Removed redundant DISTINCT work from exact matching queries, relying on the per-source unique index.
- Validated source IDs and export paths before matching/export; export parent directories are created when needed.
- Unified live output/logging for offline preparation and made offline preparation run locked release tests and a locked release build.
- Added an executable regression test for the actual PowerShell live runner and removed the duplicate post-build log replay.

- Corrected release archive layout and checksum generation: portable ZIP contents are rooted correctly; packaging errors fail the build; SHA256SUMS is ASCII and hashes only release artifacts.
- Preserved previous release outputs when the build-script preflight fails.
- Made post-import SQLite optimization best-effort so maintenance failure cannot misreport committed import data as rolled back.
- Enforced consistent CSV/TSV record widths and added malformed-row regression coverage.

- Aligned diagnostic format selection strictly with importer extensions and added a pre-import UTF-8 validity report.
- Canonicalized input paths before format checks to avoid symlink/extension mismatches.
- Added output-path safety: never overwrite existing files or registered source datasets; partial exports are deleted on failure.
- Reset stale source/match/journal/monitoring state when switching the active database.

- Removed unused direct dependencies `hex` and `thiserror`.
- Added UTF-8 validity to the diagnostic report and BOM handling for TXT/HEX as well as CSV/JSONL.
- Protected registered input datasets and existing files from export overwrite; partial export files are removed when writes fail.

- Restored the complete MIT license grant; removed a literal ellipsis that had replaced the permission text.


### Дополнительная стабилизация

- Убрано повторное открытие SQLite после импорта из UI-потока: worker возвращает соединение вместе с итогом операции.
- Повторная регистрация одного входного пути блокируется, чтобы случайный повторный импорт не создавал второй источник.

- На экране сопоставления добавлены кнопки назначения источника A или B непосредственно из списка источников.

- Приведены к единому виду тёмная палитра и компактные интервалы элементов интерфейса.


## 2026-12-04 — Desktop workflow redesign

- Replaced the plain page/list layout with a structured desktop workspace: sidebar navigation, overview metrics, source table, guided import, source selectors, match summary, export actions, monitoring and storage settings.
- Added a two-step asynchronous import flow: inspect the file first, review the report, then explicitly confirm import.
- Added asynchronous recovery of the SQLite connection after an import worker failure.
- Import now moves the existing SQLite connection into the worker instead of reopening it.
- Duplicate-source protection compares normalized canonical paths, including equivalent path spellings.
- Increased the default desktop viewport and refined dark-theme selection styling.

Verification note: these source changes have not yet been compiled or runtime-tested on Windows. See AUDIT_STATUS.md for the current release gate.


## 2.0.0 — Release pipeline consolidation (2026-12-06)

- CI now runs once per pull-request update (or manual dispatch); the duplicate branch-push run is removed.
- CI no longer regenerates or pushes Cargo.lock. The tracked lockfile is validated by locked Cargo commands.
- The Windows pipeline now assembles the same complete release set as the local packager: EXE, portable ZIP, source ZIP, offline dependency ZIP, test report and SHA-256 manifest.
- The report explicitly distinguishes automated verification from target-laptop GUI/runtime checks.
- Artifact retention increased to 30 days.
