use std::str::FromStr;

/// Normalize only syntactically valid Bitcoin addresses. Parsing verifies
/// Base58Check or SegWit checksum and rejects arbitrary text.
pub fn normalize_address(input: &str) -> Option<String> {
    let trimmed = input.trim();
    if trimmed.is_empty() {
        return None;
    }
    let parsed = bitcoin::Address::<bitcoin::address::NetworkUnchecked>::from_str(trimmed).ok()?;
    Some(parsed.assume_checked().to_string())
}

/// Validate a Base58Check P2PKH address (mainnet or test-family version).
pub fn normalize_p2pkh(input: &str) -> Option<String> {
    let address = normalize_address(input)?;
    if address.starts_with('1') || address.starts_with('m') || address.starts_with('n') {
        Some(address)
    } else {
        None
    }
}

/// Opaque 20-byte values are deliberately namespaced and can never collide
/// with a Bitcoin address during exact matching.
pub fn normalize_opaque20_hex(input: &str) -> Option<String> {
    let trimmed = input.trim();
    if trimmed.len() != 40 || !trimmed.bytes().all(|b| b.is_ascii_hexdigit()) {
        return None;
    }
    Some(format!("opaque20:{}", trimmed.to_ascii_lowercase()))
}

pub fn normalize_value(input: &str) -> Option<String> {
    normalize_address(input).or_else(|| normalize_opaque20_hex(input))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn validates_known_mainnet_addresses() {
        assert_eq!(
            normalize_address("  1BoatSLRHtKNngkdXEeobR76b53LETtpyT "),
            Some("1BoatSLRHtKNngkdXEeobR76b53LETtpyT".into())
        );
        assert_eq!(
            normalize_address("bc1qw508d6qejxtdg4y5r3zarvary0c5xw7kygt080"),
            None
        );
    }

    #[test]
    fn opaque20_is_separate_from_addresses() {
        let value = normalize_opaque20_hex("AABBCCDDEEFF00112233445566778899AABBCCDD").unwrap();
        assert!(value.starts_with("opaque20:"));
        assert_ne!(value, "aabbccddeeff00112233445566778899aabbccdd");
    }

    #[test]
    fn rejects_arbitrary_text() {
        assert_eq!(normalize_address("hello world"), None);
        assert_eq!(normalize_p2pkh("1BoatSLRHtKNngkdXEeobR76b53LETtpyT"), Some("1BoatSLRHtKNngkdXEeobR76b53LETtpyT".into()));
        assert_eq!(normalize_p2pkh("3J98t1WpEZ73CNmQviecrnyiWrnqRhWNLy"), None);
        assert_eq!(normalize_address("1BoatSLRHtKNngkdXEeobR76b53LETtpy1"), None);
    }
}
