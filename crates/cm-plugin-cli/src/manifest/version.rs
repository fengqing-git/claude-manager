//! `MAJOR.MINOR.PATCH` as the app numbers its own versions: each part 0–999999, without leading
//! zeros, pre-release or build suffixes.

use std::fmt;
use std::str::FromStr;

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Version {
    pub major: u32,
    pub minor: u32,
    pub patch: u32,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct InvalidVersion;

const MAX_PART_DIGITS: usize = 6;

fn part(text: &str) -> Result<u32, InvalidVersion> {
    let plain = (1..=MAX_PART_DIGITS).contains(&text.len())
        && text.bytes().all(|byte| byte.is_ascii_digit())
        && (text == "0" || !text.starts_with('0'));
    if plain {
        text.parse().map_err(|_| InvalidVersion)
    } else {
        Err(InvalidVersion)
    }
}

impl FromStr for Version {
    type Err = InvalidVersion;

    fn from_str(text: &str) -> Result<Self, InvalidVersion> {
        let parts: Vec<&str> = text.split('.').collect();
        let [major, minor, patch] = parts.as_slice() else {
            return Err(InvalidVersion);
        };
        Ok(Self {
            major: part(major)?,
            minor: part(minor)?,
            patch: part(patch)?,
        })
    }
}

impl fmt::Display for Version {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(formatter, "{}.{}.{}", self.major, self.minor, self.patch)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn plain_versions_only() {
        assert_eq!(
            "1.20.3".parse(),
            Ok(Version {
                major: 1,
                minor: 20,
                patch: 3
            })
        );
        assert_eq!(
            "999999.0.0"
                .parse::<Version>()
                .map(|v| v.to_string())
                .as_deref(),
            Ok("999999.0.0")
        );
        for bad in [
            "",
            "1",
            "1.2",
            "1.2.3.4",
            "01.2.3",
            "1.02.3",
            "1.2.3-beta",
            "1.2.3+4",
            "v1.2.3",
            " 1.2.3",
            "1.2.3 ",
            "1000000.0.0",
            "+1.2.3",
            "1..3",
        ] {
            assert_eq!(bad.parse::<Version>(), Err(InvalidVersion), "{bad:?}");
        }
    }
}
