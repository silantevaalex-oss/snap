# Snapshot 2.0

Snapshot is a Windows x64 desktop application for streaming import, local indexing,
and exact comparison of user-provided address datasets. It is not a wallet, does not
generate or brute-force private keys, and does not require Bitcoin Core.

## What is implemented

- Rust desktop application using eframe/egui 0.38.
- SQLite database and working data stored in a user-selected directory; default:
  `D:\\SnapshotData`.
- Streaming CSV, TSV, JSONL, TXT and HEX import; GZIP is decompressed as a stream.
- Bounded parser-to-writer queue, batched SQLite transactions and source-scoped deduplication.
- SHA-256 source fingerprinting to prevent importing identical content under another path.
- Address validation and conservative normalization using the Bitcoin library.
- Pairwise exact matching, multi-source matching, provenance, paginated results and all-pairs counts.
- Background workers for import, diagnostics, matching, exports and database operations.
- Import cancellation, persisted operation journal, import-error journal and idempotent replay.
- CSV, JSONL and TXT exports with source/record provenance; export files are created without overwriting existing files.
- Settings for batch size, queue depth, parser buffer target, cooperative CPU throttle and disk reserve.
- Deterministic matching self-test: `snapshot.exe --test-matching`.

## Address-field safety

Only these JSONL/CSV/TSV fields are indexed as addresses:

- `address`
- `legacy`
- `legacy_uncompressed`
- `nested_segwit`
- `native_segwit`

Fields such as `local_id`, `value`, `priv_hex`, `wif_compressed`,
`wif_uncompressed` and `wif` are never indexed as addresses. Private-key and WIF
fields are not included in matching results or exports.

TXT accepts checksum-valid standard Bitcoin addresses. HEX accepts exactly 40 hexadecimal
characters per line as opaque 20-byte values, kept in a separate namespace; they are not
assumed to be HASH160. Unknown BIN and BLF formats are deliberately rejected. Blockchair
numeric `value` fields are not interpreted as balances because their units are not assumed.

## Import and recovery behavior

- Format inspection samples up to 8 MiB and is evidence, not full-file certification.
- Import is explicitly confirmed after inspection; unknown or unsupported formats are rejected.
- Committed SQLite batches survive cancellation and process interruption.
- Retry replays the source from byte zero and deduplicates already committed records. GZIP is replayed rather than seeking to an unsafe compressed offset.
- The configured free-space reserve is checked before each write batch.
- Source fingerprints and normalized paths prevent accidental duplicate registration.

## Resource controls and known limits

The parser and SQLite writer are separate stages connected by a bounded queue. The
settings are cooperative controls, not operating-system hard limits: the RAM value is
an estimated batch/queue budget, and the CPU value throttles parsing periodically.
There is no OS-enforced CPU quota or hard process-memory cap.

Matching and export run in background workers. Pairwise result pages are paginated;
multi-source results retain source provenance. The current result filters cover address
substring and imported address field. `local_id` is not retained as a separate searchable
metadata column. Pairwise exports contain the full exact-match set, not only the visible
filtered page. Match/export cancellation and detailed progress reporting remain limited.

## Build on Windows 10/11 x64

Requirements:

- Rust stable MSVC toolchain for `x86_64-pc-windows-msvc`;
- Visual Studio Build Tools with **Desktop development with C++** and a Windows SDK;
- Windows x64.

Run `BUILD.bat`. It validates the toolchain and lockfile, formats/checks Rust sources,
runs release tests, builds the executable, assembles portable/source archives and writes
SHA-256 checksums. The output is placed in `dist\\`. The last known-good executable is
preserved until a new package has been assembled and verified.

A prepared offline dependency bundle contains `Cargo.lock`, `vendor\\` and
`.cargo\\config.toml`. A clean Windows PC still needs the Rust/MSVC build prerequisites
to compile the source. The portable ZIP is intended to run the already-built executable;
it does not contain a Rust compiler or Visual Studio.

## Data location

Choose a data folder on D: (recommended `D:\\SnapshotData`). The app's default source
discovery path is `D:\\baza`; discovered files are never imported automatically.
The database and working data follow the selected data directory. Keep sufficient free
space for the database, WAL and temporary files.

## Verification status

A successful CI run verifies formatting, Rust tests, strict Clippy, release compilation,
the deterministic matching self-test, benchmark smoke scenarios and packaging. It does
not prove the graphical app has been launched on your particular laptop or that its
large-file throughput meets a target. Before treating a build as a production release,
perform the Windows runtime, import/export, cancellation/restart and target-drive
performance checks listed in `AUDIT_STATUS.md`.

See [SNAPSHOT_2.0_SPEC.md](SNAPSHOT_2.0_SPEC.md) for the full requirements and
[AUDIT_STATUS.md](AUDIT_STATUS.md) for the implementation and release gate.
