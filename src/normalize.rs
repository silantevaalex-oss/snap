/// Conservative normalization: trim surrounding whitespace. Hex values are
/// case-insensitive; Bitcoin addresses and arbitrary strings remain case-sensitive.
pub fn normalize_value(input: &str) -> Option<String> {
    let trimmed = input.trim();
    if trimmed.is_empty() {
        return None;
    }
    let is_hex = trimmed.len() == 40 && trimmed.bytes().all(|b| b.is_ascii_hexdigit());
    Some(if is_hex { trimmed.to_ascii_lowercase() } else { trimmed.to_owned() })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn trims_and_normalizes_hex_only() {
        assert_eq!(normalize_value("  AABB").as_deref(), Some("AABB"));
        assert_eq!(normalize_value(" ABCDEF0123456789ABCDEF0123456789ABCDEF01 ").as_deref(),
                   Some("abcdef0123456789abcdef0123456789abcdef01"));
        assert_eq!(normalize_value(" bc1QCaseSensitive ").as_deref(), Some("bc1QCaseSensitive"));
        assert_eq!(normalize_value("  ").as_deref(), None);
    }
}
