# NEXUS 3.0

A standalone Rust desktop application that creates batches of 256 independent Bitcoin mainnet key/address records and can compare the resulting addresses against one supplied target.

## Features

- Native Windows desktop UI.
- Cryptographically secure operating-system randomness; invalid secp256k1 scalars are discarded.
- Exactly 256 private keys and 768 derived addresses per batch.
- Legacy P2PKH, Nested SegWit P2SH-P2WPKH, and Native SegWit P2WPKH.
- JSONL batch export includes private key HEX, compressed WIF, compressed public key, and all address formats.
- Optional target-address validation (Bitcoin mainnet, checksum checked) and exact comparison against all three generated address formats.
- Exact matches are written to a separate `nexus3_MATCHES_<timestamp>.jsonl` report.
- Generation and file writing run on a background thread so the desktop window remains responsive.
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

## Accuracy and limitations

NEXUS performs random key generation and exact address comparison. It does not search private-key ranges or solve BTC Puzzle. A random batch of 256 keys has a practically zero probability of matching a specific existing Bitcoin address.

The app uses the secp256k1 implementation provided by the Bitcoin Rust dependency. No separate hand-written GLV scalar multiplication is added: the built-in cryptographic implementation is retained rather than introducing unverified arithmetic or timing behavior. GLV/endomorphism techniques do not make the discrete-log problem practical or recover a private key from an address.
