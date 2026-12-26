# NEXUS 3.0

NEXUS 3.0 is a Windows desktop application dedicated to one task: generating a batch of exactly 256 independent Bitcoin mainnet key/address records per run.

## Features

- Native Rust desktop interface (egui).
- Cryptographically secure operating-system randomness.
- Valid secp256k1 private keys only; invalid scalar samples are discarded.
- Exactly 256 records per batch.
- Three Bitcoin mainnet address formats for each key:
  - Legacy P2PKH
  - Nested SegWit P2SH-P2WPKH
  - Native SegWit P2WPKH
- Each JSONL record contains the private key in HEX and compressed WIF, compressed public key, and all three addresses.
- Output directory can be selected in the application. Default: `D:\NEXUS\results`.
- Each run creates a uniquely named JSONL file; previous batches are not overwritten.

## Build on Windows

Install the Rust stable toolchain and the Visual Studio C++ Build Tools, then run:

```powershell
cargo test
cargo build --release
```

Executable: `target\release\nexus.exe`.

Or run `build.bat`.

## Output format

One JSON object per line. A batch contains exactly 256 lines.

**Security:** generated files contain wallet private keys. Keep them offline and private. Never upload them to public repositories or share them.

NEXUS generates fresh random keys. It does not scan puzzle ranges, brute-force existing wallets, or recover unknown private keys.
