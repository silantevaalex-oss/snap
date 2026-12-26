# NEXUS 3.0

A standalone Rust desktop application for generating exactly 256 independent Bitcoin mainnet key/address records per run and optionally checking them against one target address.

## Features

- Native Windows desktop UI.
- Cryptographically secure operating-system randomness; invalid secp256k1 scalars are discarded.
- Exactly 256 private keys and 768 derived addresses per batch.
- Legacy P2PKH, Nested SegWit P2SH-P2WPKH, and Native SegWit P2WPKH.
- JSONL batch export includes private key HEX, compressed WIF, compressed public key, and all address formats.
- Optional target-address validation (Bitcoin mainnet, checksum checked) and exact comparison against all three generated address formats.
- If an exact match occurs, a separate `nexus3_MATCHES_<timestamp>.jsonl` report is written. It includes the target, matched address format, and the complete corresponding key record. If there is no match, no MATCHES file is created.
- Output directory is selectable; default: `D:\NEXUS\results`. Files are created uniquely and are not overwritten.

## Build

```powershell
cargo test
cargo build --release
```

Executable: `target\release\nexus.exe`.

## Output and security

Each batch is saved as `nexus3_btc_256_<timestamp>.jsonl`. A separate MATCHES report is created only on an exact match.

Both files may contain wallet private keys. Keep them private and offline. Do not commit generated result files to Git.

NEXUS performs random generation and exact address comparison only. It does not search private-key ranges or solve BTC Puzzle. A random 256-key batch has a practically zero probability of matching a specific existing Bitcoin address.
