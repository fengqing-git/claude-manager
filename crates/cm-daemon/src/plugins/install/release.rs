//! A plugin's release: its version and which build of it. Newer means a higher version, or the
//! same version built again later.

use std::fmt;

use serde::{Deserialize, Serialize};

use crate::update::version::Version;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(try_from = "Written", into = "Written")]
pub(crate) struct Release {
    pub(crate) version: Version,
    /// From 1.
    pub(crate) build: u32,
}

impl Release {
    /// `None` unless `version` is `MAJOR.MINOR.PATCH` and `build` at least 1.
    pub(crate) fn new(version: &str, build: u32) -> Option<Self> {
        let version = Version::parse(version)?;
        (build >= 1).then_some(Self { version, build })
    }

    /// The folder a release unpacks into, such as `1.2.0+3`.
    pub(crate) fn folder(self) -> String {
        format!("{}+{}", self.version, self.build)
    }
}

impl fmt::Display for Release {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(formatter, "{} (build {})", self.version, self.build)
    }
}

/// How a release is written in the state file.
#[derive(Serialize, Deserialize)]
struct Written {
    version: String,
    build: u32,
}

impl TryFrom<Written> for Release {
    type Error = String;

    fn try_from(written: Written) -> Result<Self, Self::Error> {
        Self::new(&written.version, written.build)
            .ok_or_else(|| format!("not a release: {} build {}", written.version, written.build))
    }
}

impl From<Release> for Written {
    fn from(release: Release) -> Self {
        Self {
            version: release.version.to_string(),
            build: release.build,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn release(version: &str, build: u32) -> Release {
        Release::new(version, build).unwrap()
    }

    #[test]
    fn newer_is_a_higher_version_then_a_later_build() {
        assert!(release("1.2.0", 1) > release("1.1.9", 7));
        assert!(release("1.2.0", 2) > release("1.2.0", 1));
        assert!(
            release("1.10.0", 1) > release("1.9.0", 1),
            "numbers, not text"
        );
        assert_eq!(release("1.2.0", 1), release("1.2.0", 1));
    }

    #[test]
    fn refuses_what_is_not_a_release() {
        assert!(Release::new("1.2", 1).is_none());
        assert!(Release::new("1.2.0-beta", 1).is_none());
        assert!(Release::new("01.2.0", 1).is_none());
        assert!(Release::new("1.2.0", 0).is_none());
    }

    #[test]
    fn folders_name_exactly_one_release() {
        let one = release("1.2.0", 3);
        assert_eq!(one.folder(), "1.2.0+3");
    }

    #[test]
    fn reads_back_what_it_writes() {
        let json = serde_json::to_value(release("1.2.0", 3)).unwrap();
        assert_eq!(json, serde_json::json!({"version": "1.2.0", "build": 3}));
        assert_eq!(
            serde_json::from_value::<Release>(json).unwrap(),
            release("1.2.0", 3)
        );
        assert!(
            serde_json::from_value::<Release>(serde_json::json!({"version": "x", "build": 1}))
                .is_err()
        );
    }
}
