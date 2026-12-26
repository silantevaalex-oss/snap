# BTC Puzzle snapshots

Drop puzzle snapshot files into this folder. Snapshot's Matching page scans:

- `.txt`: exact Bitcoin addresses appearing as whitespace/comma/semicolon separated tokens.
- `.csv`: exact values in recognized columns: `address`, `value`, `legacy`,
  `legacy_uncompressed`, `nested_segwit`, `native_segwit`, or `target_address`.
- `.sv`: scanned as UTF-8 text using the same token rules as TXT.

The target must be a checksum-valid Bitcoin mainnet address. Matching is exact and
case-sensitive; no key generation or private-key recovery is performed by this
snapshot scanner.

Important: the binary layout of the `.sv` snapshot format has not yet been supplied
or documented in this repository. Binary `.sv` files are reported as unsupported
rather than guessed or silently misparsed. Provide a representative sample to add
a proper binary parser.
