# Snapshot 1.0

Snapshot is a Windows x64 desktop application for importing user-provided datasets,
normalizing supported records, building a local SQLite index, and performing exact
set-to-set matching. It does not generate, guess, or brute-force private keys.

## Current implementation

- Rust desktop shell with seven navigation sections.
- SQLite database in a user-selected data directory.
- Streaming CSV/TSV, JSONL, TXT, HEX and fixed-width BIN import.
- GZIP decompression as a stream (detected by file magic, not just extension).
- Batched SQLite writes, one writer, WAL, bounded import batches.
- Import counters and bounded error messages stored in SQLite.
- Exact normalized-string matching with SQL indexes.
- CSV export of exact matches.
- Basic unit/integration tests for normalization, formats, duplicates and exact matching.

## Build on Windows 10/11 x64

Install the stable Rust toolchain and the Visual Studio C++ Build Tools workload
(Desktop development with C++), then run:

```powershell
cargo test
cargo build --release
```

The executable is `target\release\snapshot.exe`.

## First launch

Choose a data folder on D: (recommended: `D:\SnapshotData`). Choose an input file
and import it. For comparisons, import each dataset as a separate source, then use
the Matching page to compare two source IDs.

## Supported input interpretation

- CSV/TSV: header-based. Recognized fields include `address`, `value`, `legacy`,
  `legacy_uncompressed`, `nested_segwit`, `native_segwit`, `wif`, `balance`.
  Address-like fields become searchable values. `balance` is preserved as raw source
  text and is not assigned an assumed unit.
- JSONL: extracts only `address`, `legacy`, `legacy_uncompressed`, `nested_segwit`, and `native_segwit` string fields. It does not treat `value`, WIF, or private-key fields as addresses.
- TXT: one trimmed non-empty value per line.
- HEX: one 40-character hex record per line is treated as an opaque 20-byte value.
- BIN: fixed 20-byte records, stored as opaque hex values.
- GZIP: detected from gzip magic bytes and streamed through a decoder.

Unknown binary formats are not interpreted as Bitcoin addresses. In particular,
opaque 20-byte records are not assumed to be HASH160.

## Accuracy model

Matching is exact after conservative normalization (trim whitespace; lowercase only
hex strings). Bitcoin addresses remain case-sensitive. No fuzzy matching is performed.
A match is only reported when the normalized values are equal in SQLite.

## Important limitations of this initial source package

This is a clean first implementation, not a claim of a tested production release.
The build and tests must be run on the target Windows machine before distributing it.
Large-file performance must be benchmarked on the actual D: drive and target laptop.
The database records the last committed record number as a checkpoint marker, but
automatic resume from that marker is not yet implemented. GZIP random seeking is not
implemented; a future resume implementation must replay the stream safely.
The current UI is deliberately compact. Live per-stage throughput charts, cancellation,
full resume orchestration, and richer result browsing are not yet implemented in this
initial source package and must not be treated as completed features.
