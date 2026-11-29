//! How git reads some values: booleans and paths.

use std::path::{Path, PathBuf};

/// A boolean the way `git_parse_maybe_bool` reads it; `None` when git would not read it as
/// one. Integers count when written in decimal (with an optional k, m, or g); git also reads
/// hex and octal, which are reported as `None` here, so callers err on the cautious side.
pub(crate) fn parse_bool(value: Option<&[u8]>) -> Option<bool> {
    let Some(value) = value else {
        return Some(true);
    };
    if value.is_empty() {
        return Some(false);
    }
    for word in [&b"true"[..], b"yes", b"on"] {
        if value.eq_ignore_ascii_case(word) {
            return Some(true);
        }
    }
    for word in [&b"false"[..], b"no", b"off"] {
        if value.eq_ignore_ascii_case(word) {
            return Some(false);
        }
    }
    parse_decimal(value).map(|number| number != 0)
}

fn parse_decimal(value: &[u8]) -> Option<i128> {
    let (digits, unit) = match value.last() {
        Some(b'k' | b'K' | b'm' | b'M' | b'g' | b'G') => value.split_at(value.len() - 1),
        _ => (value, &b""[..]),
    };
    let digits = digits
        .strip_prefix(b"+")
        .or_else(|| digits.strip_prefix(b"-"))
        .unwrap_or(digits);
    if digits.is_empty() || digits.len() > 30 || !digits.iter().all(u8::is_ascii_digit) {
        return None;
    }
    // Leading zeros mean octal to git; zero itself is fine either way.
    if digits.len() > 1 && digits[0] == b'0' {
        return None;
    }
    let number: i128 = std::str::from_utf8(digits).ok()?.parse().ok()?;
    if unit.is_empty() {
        Some(number)
    } else {
        Some(number.saturating_mul(1024))
    }
}

/// Where a path-valued setting points, the way git expands it: `~/` is the home folder,
/// relative paths start at `base`. `None` for forms that depend on more than that, such as
/// `~user/` or `%(prefix)/`.
pub(crate) fn expand_path(value: &[u8], base: &Path, home: &Path) -> Option<PathBuf> {
    if value.is_empty() || value.starts_with(b"%(") {
        return None;
    }
    if value == b"~" {
        return Some(home.to_owned());
    }
    if let Some(rest) = value.strip_prefix(b"~/") {
        return Some(home.join(crate::path_text::decode(rest).ok()?));
    }
    if value.starts_with(b"~") {
        return None;
    }
    let path = Path::new(crate::path_text::decode(value).ok()?);
    Some(if path.is_absolute() {
        path.to_owned()
    } else {
        base.join(path)
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_booleans_like_git() {
        assert_eq!(parse_bool(None), Some(true));
        assert_eq!(parse_bool(Some(b"")), Some(false));
        assert_eq!(parse_bool(Some(b"TRUE")), Some(true));
        assert_eq!(parse_bool(Some(b"Off")), Some(false));
        assert_eq!(parse_bool(Some(b"1")), Some(true));
        assert_eq!(parse_bool(Some(b"0")), Some(false));
        assert_eq!(parse_bool(Some(b"-3k")), Some(true));
        assert_eq!(parse_bool(Some(b"0g")), Some(false));
        assert_eq!(parse_bool(Some(b"less")), None);
        assert_eq!(parse_bool(Some(b"0x0")), None);
        assert_eq!(parse_bool(Some(b"010")), None);
        assert_eq!(parse_bool(Some(b"1 ")), None);
    }

    #[test]
    fn expands_paths_like_git() {
        let base = Path::new("/w/repo/.git");
        let home = Path::new("/Users/me");
        assert_eq!(
            expand_path(b"~/hooks", base, home),
            Some(PathBuf::from("/Users/me/hooks"))
        );
        assert_eq!(
            expand_path(b"../tools", base, home),
            Some(PathBuf::from("/w/repo/.git/../tools"))
        );
        assert_eq!(
            expand_path(b"/abs", base, home),
            Some(PathBuf::from("/abs"))
        );
        assert_eq!(expand_path(b"~other/x", base, home), None);
        assert_eq!(expand_path(b"%(prefix)/x", base, home), None);
        assert_eq!(expand_path(b"", base, home), None);
    }
}
