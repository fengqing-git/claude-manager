const SESSION: &str = "Claude Manager runtime network session";

pub(crate) fn session_name() -> Vec<u16> {
    SESSION.encode_utf16().chain([0]).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_wfp_session_has_a_valid_display_name() {
        let encoded = session_name();
        assert_eq!(encoded.last(), Some(&0));
        let name = String::from_utf16(&encoded[..encoded.len() - 1]).unwrap();
        assert_eq!(name, SESSION);
        assert!(name.len() <= 256);
        assert!(!name.chars().any(char::is_control));
    }
}
