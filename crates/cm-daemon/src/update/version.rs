//! Release versions: `MAJOR.MINOR.PATCH`, nothing else.

use std::cmp::Ordering;
use std::fmt;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub(crate) struct Version([u64; 3]);

impl Version {
    pub(crate) fn parse(text: &str) -> Option<Self> {
        let mut parts = [0_u64; 3];
        let mut pieces = text.split('.');
        for part in &mut parts {
            let piece = pieces.next()?;
            let is_plain = !piece.is_empty()
                && piece.len() <= 9
                && piece.bytes().all(|byte| byte.is_ascii_digit())
                && (piece == "0" || !piece.starts_with('0'));
            if !is_plain {
                return None;
            }
            *part = piece.parse().ok()?;
        }
        pieces.next().is_none().then_some(Self(parts))
    }

    /// This app's version.
    pub(crate) fn current() -> Self {
        Self::parse(cm_proto::VERSION).expect("the workspace version is MAJOR.MINOR.PATCH")
    }
}

impl Ord for Version {
    fn cmp(&self, other: &Self) -> Ordering {
        self.0.cmp(&other.0)
    }
}

impl PartialOrd for Version {
    fn partial_cmp(&self, other: &Self) -> Option<Ordering> {
        Some(self.cmp(other))
    }
}

impl fmt::Display for Version {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        let [major, minor, patch] = self.0;
        write!(formatter, "{major}.{minor}.{patch}")
    }
}

/// Whether `current` is older than `minimum`; an unreadable minimum requires nothing.
pub(crate) fn is_below(current: Version, minimum: &str) -> bool {
    Version::parse(minimum).is_some_and(|minimum| current < minimum)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_and_orders_plain_versions_only() {
        let v = |text| Version::parse(text).unwrap();
        assert!(v("0.1.0") < v("0.1.1"));
        assert!(v("0.9.9") < v("0.10.0"));
        assert!(v("1.0.0") > v("0.99.99"));
        assert_eq!(v("1.2.3").to_string(), "1.2.3");
        for bad in [
            "",
            "1",
            "1.2",
            "1.2.3.4",
            "1.2.x",
            "01.2.3",
            "1.2.3-beta",
            " 1.2.3",
            "1..3",
        ] {
            assert_eq!(Version::parse(bad), None, "{bad}");
        }
        assert!(is_below(v("0.1.0"), "0.2.0"));
        assert!(!is_below(v("0.2.0"), "0.2.0"));
        assert!(!is_below(v("0.2.0"), "garbage"));
        assert_eq!(Version::current().to_string(), cm_proto::VERSION);
    }
}
