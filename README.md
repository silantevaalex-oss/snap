# Snapshot + NEXUS 3.0

Snapshot is a Windows x64 desktop application for importing user-provided datasets,
normalizing supported records, building a local SQLite index, and performing exact
set-to-set matching. NEXUS 3.0 adds a local Bitcoin address batch generator.

## Current implementation

- Rust desktop shell with eight navigation sections.
- SQLite database in a user-selected data directory.
- Streaming CSV/TSV, JSONL, TXT, HEX and fixed-width BIN import.
- GZIP decompression as a stream (detected by file magic, not just extension).
- Batched SQLite writes, one writer, WAL, bounded import batches.
- Import counters and bounded error messages stored in SQLite.
- Exact normalized-string matching with SQL indexes.
- CSV export of exact matches.
- NEXUS 3.0: generate exactly 256 independent secp256k1 private keys in one run.
- For every key, derive compressed WIF, compressed public key, Legacy P2PKH,
  Nested SegWit P2SH-P2WPKH, and Native SegWit P2WPKH mainnet addresses.
- Export each batch as JSONL under the data directory's nexus3 subfolder.
- Cryptographically secure operating-system randomness; invalid secp256k1 scalars
  are discarded and regenerated.
- Unit/integration tests for normalization, formats, duplicates, exact matching,
  and the NEXUS 256-record output format.

## NEXUS 3.0

Open the NEXUS 3.0 page and press **Generate 256 addresses**. One JSON object
is written per line. The file contains private key material (private_key_hex and
wif_compressed) as well as the derived public key and three mainnet address formats.

Treat generated JSONL files as wallet secrets: keep them private, do not upload them
to public services, and do not send them to anyone. This generator creates fresh
random keys; it does not search a BTC Puzzle interval, test candidates against a
puzzle target, or recover an existing wallet key.

## Build on Windows 10/11 x64

Install the stable Rust toolchain and the Visual Studio C++ Build Tools workload
(Desktop development with C++), then run:

```powershell
cargo test
cargo build --release
```

The executable is target/release/snapshot.exe.

## First launch

Choose a data folder on D: (recommended: D:\\SnapshotData). Choose an input file
and import it. For comparisons, import each dataset as a separate source, then use
the Matching page to compare two source IDs.

## Supported input interpretation

- CSV/TSV: header-based. Recognized fields include address, value, legacy,
  legacy_uncompressed, nested_segwit, native_segwit, wif, balance.
  Address-like fields become searchable values. balance is preserved as raw source
  text and is not assigned an assumed unit.
- JSONL: extracts known string fields from each JSON object.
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

## Validation status

The source changes are committed to the feature branch. Run cargo test and
cargo build --release on the target Windows machine before treating this build as
verified. Large-file performance must be benchmarked on the actual D: drive and laptop.
