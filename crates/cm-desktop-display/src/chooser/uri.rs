//! `file://` URIs for chosen folders, as the portal answers with them.

/// `path` (absolute) as a `file://` URI: every byte but unreserved ones and `/` is
/// percent-encoded, so spaces, `%`, `#`, `?` and non-ASCII names survive any URI parser.
pub(crate) fn file_uri(path: &str) -> String {
    const HEX: &[u8; 16] = b"0123456789ABCDEF";
    let mut uri = String::with_capacity("file://".len() + path.len() * 3);
    uri.push_str("file://");
    for &byte in path.as_bytes() {
        if byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'.' | b'_' | b'~' | b'/') {
            uri.push(char::from(byte));
        } else {
            uri.push('%');
            uri.push(char::from(HEX[usize::from(byte >> 4)]));
            uri.push(char::from(HEX[usize::from(byte & 0x0f)]));
        }
    }
    uri
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn plain_paths_stay_readable() {
        assert_eq!(
            file_uri("/home/ann/my-project_2.0~"),
            "file:///home/ann/my-project_2.0~"
        );
    }

    #[test]
    fn everything_else_is_percent_encoded() {
        assert_eq!(
            file_uri("/Users/ann/My Files/100% #1?"),
            "file:///Users/ann/My%20Files/100%25%20%231%3F"
        );
        assert_eq!(file_uri("/srv/專案"), "file:///srv/%E5%B0%88%E6%A1%88");
        assert_eq!(file_uri("/a+b,c;d=e"), "file:///a%2Bb%2Cc%3Bd%3De");
    }
}
