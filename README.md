# NEXUS 3.0

A standalone Rust desktop application with a streaming audit mode for public Bitcoin-address test datasets.

## Features

- Native Windows desktop UI.
- Cryptographically secure operating-system randomness; invalid secp256k1 scalars are discarded.
- Exactly 256 generated test records and 768 derived addresses per batch.
- Legacy P2PKH, Nested SegWit P2SH-P2WPKH, and Native SegWit P2WPKH.
- JSONL batch export and optional comparison against one explicitly entered test address.
- Background generation and file writing so the desktop window remains responsive.
- **Dataset audit mode** reads the three files in the project's `target\` folder:
  - `bitcoin-puzzle-bitcoin-all-20261208.csv` — reads only the `address` column.
  - `blockchair_bitcoin_addresses_latest (1).tsv.gz` — streams GZIP without extracting it to disk.
  - `rich_addresses.txt` — reads one public address per line.
- Mainnet address checksum validation, per-file row counts, valid/invalid totals, and a JSON report at `results\test_report.json`.
- The CSV secret/private-key columns are ignored by the dataset importer.
- Dataset audit runs in a background thread and keeps memory use bounded; it does not build a full in-memory deduplication set.

## Dataset audit

Put the three input files in:

```text
<project>\target\
```

In the app, set **Project folder** to the repository root (for example `D:\snap-nexus-3-generator-polish`) and click **ПРОВЕРИТЬ ТЕСТОВЫЕ ИСТОЧНИКИ**.

The report is written to:

```text
<project>\results\test_report.json
```

The audit validates and counts public address records only. It does not compare generated private keys against large real-world address databases or search for wallet credentials.

## Build

```powershell
cargo test
cargo build --release
```

Executable: `target\release\nexus.exe`.

## Output and security

Generated batch JSONL files include private-key material. Keep them private and offline. Do not commit generated result files to Git.

## Accuracy and limitations

Random generation is not a practical way to find the private key for an existing Bitcoin address. The dataset audit is an import/format validation step, not a private-key search engine.

The app retains the secp256k1 implementation provided by the Bitcoin Rust dependency. No separate hand-written GLV scalar multiplication is introduced without verified correctness and benchmarks. GLV/endomorphism techniques do not make the discrete-log problem practical.
