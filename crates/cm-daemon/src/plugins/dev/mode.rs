//! `plugins/developer.json`: developer mode's switch on this computer, whose it is, why it last
//! went off by itself, and what the store last said of its person, for when the store can't be
//! asked. A file that can't be read counts as developer mode being off.

use std::io;
use std::path::Path;

use cm_proto::DevTurnedOff;
use serde::{Deserialize, Serialize};

use super::identity::Developer;
use crate::plugins::install::write_atomically;

const VERSION: u32 = 1;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct Mode {
    pub(crate) v: u32,
    pub(crate) enabled: bool,
    /// Who turned it on: it is theirs only.
    pub(crate) person: Option<String>,
    pub(crate) turned_off: Option<DevTurnedOff>,
    /// The store's last answer about a person.
    pub(crate) known: Option<Known>,
}

impl Default for Mode {
    fn default() -> Self {
        Self {
            v: VERSION,
            enabled: false,
            person: None,
            turned_off: None,
            known: None,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct Known {
    pub(crate) person: String,
    /// `None`: not a developer.
    pub(crate) developer: Option<Developer>,
}

impl Mode {
    pub(crate) fn load(path: &Path) -> Self {
        let bytes = match std::fs::read(path) {
            Ok(bytes) => bytes,
            Err(error) if error.kind() == io::ErrorKind::NotFound => return Self::default(),
            Err(error) => {
                tracing::warn!(%error, "could not read developer mode's switch; it is off");
                return Self::default();
            }
        };
        match serde_json::from_slice::<Self>(&bytes) {
            Ok(mode) if mode.v == VERSION => mode,
            _ => {
                tracing::warn!("developer mode's switch is damaged; it is off");
                Self::default()
            }
        }
    }

    pub(crate) fn save(&self, path: &Path) -> io::Result<()> {
        let json = serde_json::to_vec_pretty(self).map_err(io::Error::other)?;
        write_atomically(path, &json)
    }

    /// What the store last said of `person`.
    pub(crate) fn known_for(&self, person: &str) -> Option<&Known> {
        self.known.as_ref().filter(|known| known.person == person)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn is_off_until_saved_on_and_off_again_when_damaged() {
        let folder = tempfile::tempdir().unwrap();
        let path = folder.path().join("developer.json");
        assert_eq!(Mode::load(&path), Mode::default());
        let mode = Mode {
            enabled: true,
            person: Some("u-1".into()),
            known: Some(Known {
                person: "u-1".into(),
                developer: None,
            }),
            ..Mode::default()
        };
        mode.save(&path).unwrap();
        assert_eq!(Mode::load(&path), mode);
        assert!(mode.known_for("u-1").is_some() && mode.known_for("u-2").is_none());
        std::fs::write(&path, b"{").unwrap();
        assert!(!Mode::load(&path).enabled);
        std::fs::write(&path, br#"{"v":2,"enabled":true}"#).unwrap();
        assert!(!Mode::load(&path).enabled);
    }
}
