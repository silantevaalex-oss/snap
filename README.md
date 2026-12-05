# Snapshot 2.0

Snapshot is a Windows x64 desktop application for streaming import, local indexing,
and exact comparison of user-provided datasets. It does not generate, guess, or
brute-force private keys and does not require Bitcoin Core.

## Current implementation

- Rust desktop application using eframe/egui.
- SQLite database stored in a user-selected data directory (default: `D:\\SnapshotData`).
- Streaming CSV/TSV, JSONL, TXT and HEX import; unverified BIN/BLF formats are rejected.
- GZIP decompression as a stream, detected by gzip magic bytes.
- Batched SQLite writes, WAL, prepared statements and bounded import batches.
- Import counters, duplicate counts and bounded error messages stored in SQLite.
- Exact indexed matching between imported sources.
- Streaming CSV, JSONL and TXT exports of unique exact matches.
- Tests for normalization, exact matching, duplicate handling, and exclusion of metadata/WIF
  fields from JSONL and CSV address indexes.

## Address-field safety

Only the following fields are indexed from JSONL and header-based CSV/TSV:

- `address`
- `legacy`
- `legacy_uncompressed`
- `nested_segwit`
- `native_segwit`

The following fields are never treated as addresses: `local_id`, `value`,
`priv_hex`, `wif_compressed`, `wif_uncompressed`, and `wif`.
They are metadata or private-key material and are excluded from the searchable index.

TXT imports standard Bitcoin addresses (Legacy/Base58Check, SegWit and Taproot) only when their checksums and encodings validate. HEX imports exactly 40 hexadecimal characters per line as opaque
20-byte values, namespaced separately from Bitcoin addresses. BIN is deliberately
rejected until its actual record structure is verified. Opaque 20-byte records are not
assumed to be HASH160 or valid Bitcoin addresses. Arbitrary text and invalid address checksums
are rejected.

CSV/TSV imports only the address fields listed above. A file with no supported address
column is rejected instead of silently indexing arbitrary columns. The `value` column
is not an address column; source-specific numeric balances are not assigned assumed
units.

## Accuracy model

Matching is exact after validation and conservative normalization. Base58Check and
SegWit addresses are parsed with checksum validation and normalized by the Bitcoin parser; Base58 address text remains case-sensitive.
Opaque 20-byte hex values are lowercased and stored with a separate `opaque20:` namespace,
so they cannot collide with address strings. No fuzzy matching is performed.

## Build on Windows 10/11 x64

Install the stable Rust MSVC toolchain and Visual Studio Build Tools workload
**Desktop development with C++**, then run `BUILD.bat`. It creates Cargo.lock if absent,
checks formatting, runs release tests, builds the executable, and stages release archives.
The executable is `dist\\snapshot.exe` after a successful build. No Windows build or
test result is claimed until the script has actually completed on Windows.

## Terminal matching self-test

After building, run the deterministic matching test without opening the desktop window:

```powershell
.\dist\snapshot.exe --test-matching
```

Or run `TEST_MATCHING.bat` from the project folder. The test creates a temporary SQLite database, checks pairwise exact matches, multi-source matches, source provenance and source-order invariance, then prints `MATCHING SELF-TEST: PASS` or `FAIL`. Exit code is 0 on success and 1 on failure. It does not read or modify the user's production database.

## First launch

Choose a data folder on D: (recommended: `D:\\SnapshotData`). Choose an input file, run the asynchronous format inspection, review its report, and explicitly confirm the import. For comparisons, import each dataset as a separate source, then use
the Matching page to compare two source IDs.

## Remaining engineering work

The current source is an in-progress implementation, not a production-verified release. The Import page discovers only the five approved filenames in `D:\\baza`, verifies the GZIP signature and never imports automatically. Before every import, the inspector samples up to 8 MiB, reports candidate format, extension-selected CSV/TSV delimiter, headers and valid-address/opaque20/error counts. The sample is evidence, not full-file certification. TXT accepts checksum-valid standard Bitcoin addresses including SegWit and Taproot; HEX lines are namespaced as opaque20; BIN and BLF remain blocked. Blockchair TSV is accepted only when an approved address header and valid address samples are present; numeric balances are not interpreted. GZIP header probing preserves the full stream. Unknown extensions and delimited files without approved address columns are rejected. Fatal errors and user cancellation preserve already committed batches and mark the source failed or paused; retrying the same unchanged file replays from byte zero and deduplicates committed rows. Progress snapshots are shown in Monitoring, matching previews up to 100 values, and results export as CSV/JSONL/TXT.

Imports retain committed batches and can be replayed from byte zero after interruption; GZIP inputs are replayed rather than seeking to compressed offsets. The Settings page exposes bounded batch size, queue depth, disk reserve and a cooperative parser CPU throttle. The Results page supports substring search, address-field filtering, sorting and 100-row pages; CSV/JSONL exports include source field and record provenance. Reproducible import, matching and system-load benchmarks are available. The Windows CI generates and commits Cargo.lock on branch pushes. prepare_offline.bat generates the vendor tree and .cargo/config.toml, verifies locked offline tests/build, and packages these files with Cargo.lock into dist\snapshot-offline-deps.zip.

Large-file performance must be benchmarked on the target D: drive and laptop before
making throughput claims.


## Full Snapshot 2.0 specification

The complete product, architecture, import-safety, performance, recovery, testing, and offline-release requirements are recorded in [SNAPSHOT_2.0_SPEC.md](SNAPSHOT_2.0_SPEC.md). The current implementation and pending work are tracked separately in [AUDIT_STATUS.md](AUDIT_STATUS.md).

## Diagnostics, matching and exports

The Import page inspects a bounded 8 MiB sample before every import. It reports detected candidate format, GZIP signature, UTF-8 validity, CSV/TSV delimiter and headers, and sample counts for valid addresses, opaque20 values and invalid rows. This is sample-based diagnostics, not a full-file certification; opaque BIN and BLF remain blocked.

Within each source, exact duplicate normalized values are deduplicated by a unique SQLite index. Existing duplicate rows are collapsed during database open and source counters are recalculated. The redesigned desktop workspace provides source selectors and a preview of up to 100 exact matches. Results can be streamed to CSV, JSONL or TXT. Exports refuse to overwrite existing files or registered input datasets; incomplete exports are removed on write errors. The Journal page can display the latest 500 import errors.

## Windows build

Requirements: Windows 10/11 x64, Rust stable MSVC toolchain, and Visual Studio Build Tools with the C++ build tools/Windows SDK. Run `BUILD.bat`: it creates Cargo.lock if absent, checks formatting, runs locked release tests, builds the executable, and creates source/portable archives plus SHA-256 checksums. The terminal stays open and the full log is saved as `dist\\build-log.txt`. On a machine with vendored dependencies and `.cargo/config.toml`, Cargo runs offline.

To prepare dependencies for an offline machine, run `prepare_offline.bat` once on an internet-connected Windows machine with Rust installed. Keep `Cargo.lock`, `vendor/` and `.cargo/config.toml` together. Preparation verifies metadata, runs release tests and builds the release binary in offline mode. Copy the project folder to the offline PC and run `BUILD.bat`. A clean PC still needs the Rust MSVC compiler and Windows SDK; dependency vendoring does not bundle a compiler.

## Live import control and storage location

The Monitoring page receives periodic progress snapshots with physical bytes read, total input bytes, parsed records, inserted rows, duplicates and errors. Import runs on a worker thread. The user can request cancellation; cancellation is cooperative at input-record/chunk boundaries and marks the source as paused while preserving committed batches; the partial source is not marked completed. This preserves committed batches rather than rolling them back. A retry replays the file from byte zero; it is idempotent, but it does not seek directly to the last checkpoint.

The Settings page lets the user choose the data directory. The choice is persisted in `snapshot.settings` beside the executable; `SNAPSHOT_DATA_DIR` overrides it. The default remains `D:\SnapshotData`. Resource settings are stored as `snapshot.resources.json` inside the selected data directory and are applied to the next import. The CPU percentage is a cooperative parser duty target, not an operating-system hard CPU quota.

The importer caps individual TXT/HEX/JSONL lines at 8 MiB without allowing an oversized line to grow memory without bound. A disk-space preflight checks the selected data volume before import; the estimate is conservative for plain files and only a minimum reserve for compressed input, whose expansion ratio cannot be known from its compressed size.

The Windows scripts set a project-local `.cargo-home` by default so downloaded Rust crate caches stay beside the project (for example on D:) rather than filling the Windows system drive. An explicitly preconfigured CARGO_HOME is respected.


## Resource limits and benchmarks

Settings provides a bounded importer profile: target memory budget 32–256 MiB, batch rows 1,000–20,000, queue depth 1–4 batches, free-disk reserve 256–8,192 MiB, and cooperative parser throttle 25–100%. The memory target scales the maximum row count using a conservative 512-byte-per-record estimate; it is not an OS-enforced process memory ceiling, since actual record sizes vary. The importer still uses exactly one parser and one SQLite writer; this avoids multiplying memory use on a 16 GiB laptop. The CPU control inserts short pauses every 1,000 parsed records and is an approximate duty control, not a hard Windows process affinity/quota.

Run reproducible benchmarks from the project root using a dedicated folder on the target D: drive:

- set SNAPSHOT_BENCH_DIR=D:\SnapshotBench
- set SNAPSHOT_BENCH_ROWS=250000
- cargo bench --locked --bench import_bench
- cargo bench --locked --bench matching_bench
- cargo bench --locked --bench system_load_bench

Each benchmark prints one JSON measurement line. The system-load benchmark samples process peak RSS and CPU utilization while importing. Repeat runs on an idle laptop and report hardware, Windows power mode, filesystem and drive type; do not compare runs made with different settings.
