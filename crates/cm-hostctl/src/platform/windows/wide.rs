//! UTF-16 strings for Win32 calls.

/// `text` as a NUL-terminated UTF-16 string. An interior NUL would silently cut the string
/// short, so callers that pass outside input check for one first.
pub(super) fn to_wide(text: &str) -> Vec<u16> {
    text.encode_utf16().chain(std::iter::once(0)).collect()
}

/// The text before the first NUL (or all of it), replacing invalid UTF-16.
pub(super) fn from_wide(units: &[u16]) -> String {
    let end = units
        .iter()
        .position(|&unit| unit == 0)
        .unwrap_or(units.len());
    String::from_utf16_lossy(&units[..end])
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn round_trips_text_with_a_terminating_nul() {
        let wide = to_wide("héllo 🦀");
        assert_eq!(wide.last(), Some(&0));
        assert_eq!(from_wide(&wide), "héllo 🦀");
    }

    #[test]
    fn stops_at_the_first_nul_or_the_end() {
        assert_eq!(from_wide(&[0x41, 0, 0x42]), "A");
        assert_eq!(from_wide(&[0x41, 0x42]), "AB");
        assert_eq!(from_wide(&[]), "");
    }
}
