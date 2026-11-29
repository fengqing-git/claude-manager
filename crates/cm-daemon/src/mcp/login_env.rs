//! The environment MCP servers on this computer start with, and that `${…}` in their
//! settings is filled in from. A daemon started from the app has the bare environment apps
//! get, so on a Mac it is read once from the login shell, as a new terminal window has it,
//! and read again in the background after a while. On Windows programs already get the
//! user's environment.

use std::collections::BTreeMap;
use std::fmt;
use std::path::PathBuf;
use std::sync::{Arc, Mutex, PoisonError};
use std::time::Duration;

use tokio::time::Instant;

/// How long the login shell may take, startup files included.
#[cfg_attr(windows, allow(dead_code))]
const SHELL_LIMIT: Duration = Duration::from_secs(15);
/// After this, the next use reads it again in the background.
const FRESH_FOR: Duration = Duration::from_secs(300);
/// Where programs are commonly installed, for when the login shell cannot be asked.
#[cfg_attr(windows, allow(dead_code))]
const FALLBACK_PATH: &str = "/opt/homebrew/bin:/usr/local/bin:/usr/bin:/bin:/usr/sbin:/sbin";

/// Variable names and values; the values may be secrets and never show in `Debug`.
#[derive(Clone, Default, PartialEq, Eq)]
pub(crate) struct Environment(BTreeMap<String, String>);

impl fmt::Debug for Environment {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.debug_set().entries(self.0.keys()).finish()
    }
}

impl Environment {
    pub(crate) fn from_pairs(pairs: impl IntoIterator<Item = (String, String)>) -> Self {
        Self(pairs.into_iter().collect())
    }

    /// Windows compares names without regard to case.
    pub(crate) fn get(&self, name: &str) -> Option<&str> {
        self.0.get(name).map(String::as_str).or_else(|| {
            cfg!(windows)
                .then(|| {
                    self.0
                        .iter()
                        .find(|(key, _)| key.eq_ignore_ascii_case(name))
                        .map(|(_, value)| value.as_str())
                })
                .flatten()
        })
    }

    pub(crate) fn iter(&self) -> impl Iterator<Item = (&String, &String)> {
        self.0.iter()
    }
}

pub(crate) struct LoginEnvironment {
    home: PathBuf,
    state: Mutex<State>,
    /// Lets only one reading run at a time.
    reading: tokio::sync::Mutex<()>,
}

#[derive(Default)]
struct State {
    value: Option<(Arc<Environment>, Instant)>,
    is_refreshing: bool,
    /// Tests give the environment; it is never read from a shell.
    is_fixed: bool,
}

impl LoginEnvironment {
    pub(crate) fn new(home: PathBuf) -> Arc<Self> {
        Arc::new(Self {
            home,
            state: Mutex::default(),
            reading: tokio::sync::Mutex::new(()),
        })
    }

    /// Always `environment`, for tests: no shell is asked.
    #[cfg(all(test, unix))]
    pub(crate) fn fixed(environment: Environment) -> Arc<Self> {
        Arc::new(Self {
            home: PathBuf::new(),
            state: Mutex::new(State {
                value: Some((Arc::new(environment), Instant::now())),
                is_refreshing: false,
                is_fixed: true,
            }),
            reading: tokio::sync::Mutex::new(()),
        })
    }

    /// The environment; the first call waits for the login shell, later ones never do.
    pub(crate) async fn get(self: &Arc<Self>) -> Arc<Environment> {
        {
            let mut state = self.state.lock().unwrap_or_else(PoisonError::into_inner);
            if let Some((value, read_at)) = &state.value {
                let value = Arc::clone(value);
                if read_at.elapsed() > FRESH_FOR && !state.is_refreshing && !state.is_fixed {
                    state.is_refreshing = true;
                    let this = Arc::clone(self);
                    tokio::spawn(async move { this.read().await });
                }
                return value;
            }
        }
        self.read().await
    }

    async fn read(self: &Arc<Self>) -> Arc<Environment> {
        let _reading = self.reading.lock().await;
        {
            let mut state = self.state.lock().unwrap_or_else(PoisonError::into_inner);
            if let Some((value, read_at)) = &state.value
                && read_at.elapsed() <= FRESH_FOR
            {
                let value = Arc::clone(value);
                state.is_refreshing = false;
                return value;
            }
        }
        let home = self.home.clone();
        let value = tokio::task::spawn_blocking(move || Arc::new(read_now(home)))
            .await
            .unwrap_or_else(|_| Arc::new(fallback()));
        let mut state = self.state.lock().unwrap_or_else(PoisonError::into_inner);
        state.value = Some((Arc::clone(&value), Instant::now()));
        state.is_refreshing = false;
        value
    }
}

#[cfg(unix)]
fn read_now(home: PathBuf) -> Environment {
    let Some(shell) = cm_platform::login_shell() else {
        tracing::warn!("no login shell to read the environment from; MCP servers get a basic one");
        return fallback();
    };
    match cm_platform::login_environment(&shell, &home, SHELL_LIMIT) {
        Ok(pairs) => {
            tracing::debug!(
                variables = pairs.len(),
                "read the login shell's environment"
            );
            Environment::from_pairs(pairs)
        }
        Err(error) => {
            tracing::warn!(error = %crate::errors::Chain(&error), "could not read the login shell's environment; MCP servers get a basic one");
            fallback()
        }
    }
}

#[cfg(not(unix))]
fn read_now(_home: PathBuf) -> Environment {
    fallback()
}

/// This daemon's own environment; on a Mac with the common program folders in `PATH`.
fn fallback() -> Environment {
    #[cfg_attr(windows, allow(unused_mut))]
    let mut environment = Environment::from_pairs(std::env::vars());
    #[cfg(unix)]
    {
        let path = match environment.get("PATH") {
            Some(path) if !path.is_empty() => format!("{FALLBACK_PATH}:{path}"),
            _ => FALLBACK_PATH.to_owned(),
        };
        environment.0.insert("PATH".into(), path);
    }
    environment
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn values_never_show_in_debug_output() {
        let environment = Environment::from_pairs([("TOKEN".to_owned(), "hunter2".to_owned())]);
        assert_eq!(format!("{environment:?}"), r#"{"TOKEN"}"#);
        assert_eq!(environment.get("TOKEN"), Some("hunter2"));
        assert_eq!(environment.get("OTHER"), None);
    }

    #[cfg(unix)]
    #[test]
    fn the_fallback_finds_common_program_folders() {
        let path = fallback().get("PATH").unwrap().to_owned();
        assert!(
            path.starts_with("/opt/homebrew/bin:/usr/local/bin"),
            "{path}"
        );
    }
}
