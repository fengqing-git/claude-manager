//! Vendors' usage endpoints, asked with the sign-in the agent keeps on this computer
//! (agent-speed `spec/QUOTAS.md` 9.5–9.10): Gemini CLI's Google sign-in, Kimi Code's token,
//! Factory Droid's API key and Qoder's browser session. A credential is read right before its
//! request, used for it alone and dropped; only the vendor's own hosts are ever asked.

mod cookies;
mod credential;
mod droid;
mod gemini;
mod http;
mod kimi;
mod qoder;
#[cfg(test)]
mod tests;

use std::path::PathBuf;

use cm_proto::{HostAgentKind, TeamQuotaSource};
use jiff::Timestamp;

pub(in crate::team) use self::gemini::family as gemini_family;
use super::window::{Failure, Fingerprint, Snapshot, Window};

/// Which vendor reads an agent's usage.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub(in crate::team) enum Vendor {
    Gemini,
    Kimi,
    Droid,
    Qoder,
}

/// Where the agent keeps its sign-in: the user's home folder and the environment the agent runs
/// with. Build it with [`Place::new`].
pub(in crate::team) struct Place {
    pub(in crate::team) home: PathBuf,
    pub(in crate::team) env: Vec<(String, String)>,
    /// A stand-in server on 127.0.0.1 that tests send every request to.
    #[cfg(test)]
    base: Option<url::Url>,
}

impl Place {
    pub(in crate::team) fn new(home: PathBuf, env: Vec<(String, String)>) -> Self {
        Self {
            home,
            env,
            #[cfg(test)]
            base: None,
        }
    }

    /// The agent's value of `name` when set and not blank; names ignore case on Windows, as
    /// the system does.
    fn var(&self, name: &str) -> Option<&str> {
        self.env
            .iter()
            .find(|(key, _)| {
                if cfg!(windows) {
                    key.eq_ignore_ascii_case(name)
                } else {
                    key == name
                }
            })
            .map(|(_, value)| value.trim())
            .filter(|value| !value.is_empty())
    }
}

impl std::fmt::Debug for Place {
    /// Names only: the environment can hold keys (`FACTORY_API_KEY`).
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter
            .debug_struct("Place")
            .field("home", &self.home)
            .field(
                "env",
                &self.env.iter().map(|(key, _)| key).collect::<Vec<_>>(),
            )
            .finish()
    }
}

impl Vendor {
    /// `None` for kinds read another way.
    pub(in crate::team) fn of(kind: HostAgentKind, cli: Option<&str>) -> Option<Self> {
        match (kind, cli) {
            (HostAgentKind::Gemini, _) => Some(Self::Gemini),
            (HostAgentKind::Cli, Some("kimi")) => Some(Self::Kimi),
            (HostAgentKind::Cli, Some("droid")) => Some(Self::Droid),
            (HostAgentKind::Cli, Some("qoder")) => Some(Self::Qoder),
            _ => None,
        }
    }

    /// The only hosts it ever talks to.
    pub(in crate::team) fn hosts(self) -> &'static [&'static str] {
        match self {
            Self::Gemini => gemini::HOSTS,
            Self::Kimi => kimi::HOSTS,
            Self::Droid => droid::HOSTS,
            Self::Qoder => &qoder::SITES,
        }
    }

    /// What tells its credential apart now, read without decrypting anything or asking the
    /// user; `None` when there is no credential at all. Blocking.
    pub(in crate::team) fn fingerprint(self, place: &Place) -> Option<Fingerprint> {
        match self {
            Self::Gemini => Fingerprint::of_file(&gemini::credential_path(place)),
            Self::Kimi => Fingerprint::of_file(&kimi::credential_path(place)?),
            Self::Droid => droid::fingerprint(place),
            Self::Qoder => cookies::fingerprint(&place.home, &qoder::SITES),
        }
    }

    /// One read. Credentials are read fresh inside, used for this request only, then dropped.
    /// Qoder's may make macOS ask for a browser's keychain item.
    pub(in crate::team) async fn read(self, place: &Place) -> Result<Snapshot, Failure> {
        match self {
            Self::Gemini => gemini::read(place).await,
            Self::Kimi => kimi::read(place).await,
            Self::Droid => droid::read(place).await,
            Self::Qoder => qoder::read(place, cookies::system_unlock()).await,
        }
    }

    /// For logs.
    fn name(self) -> &'static str {
        match self {
            Self::Gemini => "gemini",
            Self::Kimi => "kimi",
            Self::Droid => "droid",
            Self::Qoder => "qoder",
        }
    }
}

/// Lets a browser whose keychain item the user refused be asked again.
pub(in crate::team) fn forget_keychain_refusals() {
    cookies::forget_refusals();
}

/// A reading of `windows`, `Failed` when the vendor named none.
fn snapshot(observed_at: Timestamp, windows: Vec<Window>) -> Result<Snapshot, Failure> {
    if windows.is_empty() {
        return Err(Failure::Failed);
    }
    Ok(Snapshot::new(
        TeamQuotaSource::Vendor,
        observed_at,
        ordered(windows),
    ))
}

/// Unnamed windows by length (no length last), then the named ones grouped by name in the order
/// the vendor gave them, each group by length.
fn ordered(windows: Vec<Window>) -> Vec<Window> {
    let mut names: Vec<String> = Vec::new();
    for window in &windows {
        if let Some(name) = &window.name
            && !names.contains(name)
        {
            names.push(name.clone());
        }
    }
    let mut keyed: Vec<_> = windows
        .into_iter()
        .map(|window| {
            let group = window.name.as_ref().map_or(0, |name| {
                1 + names.iter().position(|known| known == name).unwrap_or(0)
            });
            (group, window.minutes.unwrap_or(u32::MAX), window)
        })
        .collect();
    keyed.sort_by_key(|(group, minutes, _)| (*group, *minutes));
    keyed.into_iter().map(|(_, _, window)| window).collect()
}

/// The first of `keys` the object has with a value other than null.
fn pick<'a>(object: &'a serde_json::Value, keys: &[&str]) -> Option<&'a serde_json::Value> {
    keys.iter()
        .filter_map(|key| object.get(key))
        .find(|value| !value.is_null())
}
