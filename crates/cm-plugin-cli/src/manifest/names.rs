//! The names a manifest uses: slugs, placement ids, Cargo package names, host names and file
//! paths. Paths are plain ASCII names that unpack the same way on macOS, Windows and Linux.

pub const MIN_SLUG_LEN: usize = 3;
pub const MAX_SLUG_LEN: usize = 40;
pub const MAX_ID_LEN: usize = 32;
pub const MAX_PACKAGE_LEN: usize = 64;
pub const MAX_HOST_LEN: usize = 253;
pub const MAX_LABEL_LEN: usize = 63;
pub const MAX_PATH_LEN: usize = 200;
pub const MAX_SEGMENT_LEN: usize = 64;

fn is_lower_or_digit(byte: u8) -> bool {
    byte.is_ascii_lowercase() || byte.is_ascii_digit()
}

/// 3–40 lowercase letters and digits, in groups joined by single hyphens.
pub fn is_slug(slug: &str) -> bool {
    (MIN_SLUG_LEN..=MAX_SLUG_LEN).contains(&slug.len())
        && slug
            .split('-')
            .all(|group| !group.is_empty() && group.bytes().all(is_lower_or_digit))
}

/// A placement id: a lowercase letter, then up to 31 lowercase letters, digits and hyphens.
pub fn is_id(id: &str) -> bool {
    match id.as_bytes() {
        [first, rest @ ..] => {
            id.len() <= MAX_ID_LEN
                && first.is_ascii_lowercase()
                && rest
                    .iter()
                    .all(|&byte| is_lower_or_digit(byte) || byte == b'-')
        }
        [] => false,
    }
}

/// A Cargo package name: a letter or `_`, then up to 63 letters, digits, `_` and `-`.
pub fn is_package(name: &str) -> bool {
    match name.as_bytes() {
        [first, rest @ ..] => {
            name.len() <= MAX_PACKAGE_LEN
                && (first.is_ascii_alphabetic() || *first == b'_')
                && rest
                    .iter()
                    .all(|&byte| byte.is_ascii_alphanumeric() || matches!(byte, b'_' | b'-'))
        }
        [] => false,
    }
}

/// A lowercase DNS name of at least two labels whose last label is letters only (or `xn--`):
/// no IP address, wildcard, port, trailing dot or `localhost`.
pub fn is_host(host: &str) -> bool {
    let labels: Vec<&str> = host.split('.').collect();
    let top_level = labels.last().is_some_and(|top| {
        top.starts_with("xn--") || (top.len() >= 2 && top.bytes().all(|b| b.is_ascii_lowercase()))
    });
    host.len() <= MAX_HOST_LEN
        && labels.len() >= 2
        && labels.iter().all(|l| is_label(l))
        && top_level
}

fn is_label(label: &str) -> bool {
    (1..=MAX_LABEL_LEN).contains(&label.len())
        && !label.starts_with('-')
        && !label.ends_with('-')
        && label
            .bytes()
            .all(|byte| is_lower_or_digit(byte) || byte == b'-')
}

/// A relative path of 1–200 bytes whose names are 1–64 of `A-Z a-z 0-9 _ - .`, start with a
/// letter, a digit or `_`, do not end with `.` and are not Windows device names.
pub fn is_path(path: &str) -> bool {
    !path.is_empty() && path.len() <= MAX_PATH_LEN && path.split('/').all(is_segment)
}

/// One name of [`is_path`].
pub fn is_segment(segment: &str) -> bool {
    match segment.as_bytes() {
        [first, rest @ ..] => {
            segment.len() <= MAX_SEGMENT_LEN
                && (first.is_ascii_alphanumeric() || *first == b'_')
                && rest
                    .iter()
                    .all(|&byte| byte.is_ascii_alphanumeric() || matches!(byte, b'_' | b'-' | b'.'))
                && !segment.ends_with('.')
                && !is_device_name(segment)
        }
        [] => false,
    }
}

/// `CON`, `PRN`, `AUX`, `NUL`, `COM1`–`COM9` and `LPT1`–`LPT9`, in any case and with any
/// extension: Windows opens the device instead of the file.
pub fn is_device_name(segment: &str) -> bool {
    let stem = segment
        .split('.')
        .next()
        .unwrap_or_default()
        .to_ascii_uppercase();
    match stem.as_bytes() {
        b"CON" | b"PRN" | b"AUX" | b"NUL" => true,
        [b'C', b'O', b'M', digit] | [b'L', b'P', b'T', digit] => (b'1'..=b'9').contains(digit),
        _ => false,
    }
}

/// The extension of a path's last name, lowercased: `png` for `assets/Icon.PNG`.
pub fn extension(path: &str) -> Option<String> {
    let name = path.rsplit('/').next().unwrap_or(path);
    name.rsplit_once('.')
        .map(|(_, extension)| extension.to_ascii_lowercase())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn slugs() {
        for good in ["abc", "weather-helper", "a1-b2-c3", &"a".repeat(40)] {
            assert!(is_slug(good), "{good}");
        }
        for bad in [
            "ab",
            "-abc",
            "abc-",
            "a--b",
            "Abc",
            "ab_c",
            "ab c",
            &"a".repeat(41),
        ] {
            assert!(!is_slug(bad), "{bad}");
        }
    }

    #[test]
    fn ids_and_packages() {
        assert!(is_id("main") && is_id("a-1") && is_id(&format!("a{}", "b".repeat(31))));
        assert!(!is_id("") && !is_id("1a") && !is_id("Main") && !is_id(&"a".repeat(33)));
        assert!(is_package("quota-alerts") && is_package("_x") && is_package("A_b-9"));
        assert!(!is_package("") && !is_package("9x") && !is_package("a.b"));
        assert!(!is_package(&format!("a{}", "b".repeat(64))));
    }

    #[test]
    fn hosts() {
        for good in [
            "api.open-meteo.com",
            "a.io",
            "xn--fiq228c.xn--55qx5d",
            "x.y.z.museum",
        ] {
            assert!(is_host(good), "{good}");
        }
        for bad in [
            "localhost",
            "192.168.1.10",
            "*.example.com",
            "example.com.",
            "example.com:443",
            "Example.com",
            "-a.com",
            "a.c",
            "a.c0m",
        ] {
            assert!(!is_host(bad), "{bad}");
        }
    }

    #[test]
    fn paths() {
        for good in ["assets/icon.png", "a/b/c.md", "_x", "1.md", "docs/zh-TW.md"] {
            assert!(is_path(good), "{good}");
        }
        for bad in [
            "",
            "/abs",
            "a//b",
            "./a",
            "../a",
            "a/../b",
            "a\\b",
            "a b",
            ".hidden",
            "-x",
            "dot.",
            "assets/con.png",
            "LPT9",
            "com1.txt",
            &format!("{}.md", "a".repeat(62)),
            &"a/".repeat(100),
        ] {
            assert!(!is_path(bad), "{bad:?}");
        }
        assert!(!is_device_name("COM0") && !is_device_name("console"));
        assert_eq!(extension("assets/Icon.PNG").as_deref(), Some("png"));
        assert_eq!(extension("a.b/c"), None);
    }
}
