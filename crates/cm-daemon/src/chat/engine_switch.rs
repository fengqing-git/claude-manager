//! Whether tabs that start now run on the daemon's engine (stage2.md, 遷移與回退): the person's
//! preference, then the server's flag, then the build's default
//! (`cm_model::ChatEnginePreference::choose`).
//!
//! The flag comes with the update check's `GET /v1/updates` as `disabledFeatures` (backend
//! `docs/api.md` §4.19): a name this daemon knows that is there turns the feature off, whatever
//! its value; names it does not know are passed over. A check that fails, or whose answer is not
//! of the right shape, leaves the last known state as it was: it neither turns the engine off
//! nor on again. That state is kept in `<data>/server-features.json`, so a restart keeps it too.
//! The server can only take the engine away; the person's own preference is never written.

use std::path::{Path, PathBuf};
use std::sync::{Mutex, MutexGuard, PoisonError};

use cm_model::{ChatEngineChoice, ChatEngineReason, Preferences, Profile};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use tokio::sync::watch;

const FILE: &str = "server-features.json";
/// The name the server gives the daemon's engine.
pub(crate) const CHAT_ENGINE: &str = "chatEngine";
const MAX_REASON_CHARS: usize = 200;
const MAX_FILE_BYTES: u64 = 64 * 1024;

/// What the server last said it turned off.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct ServerFeatures {
    #[serde(default)]
    pub(crate) is_chat_engine_off: bool,
    /// The server's words for it, as plain text on one line.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(crate) chat_engine_reason: Option<String>,
}

/// The update check's answer, as far as the switch reads it: `None` until one came.
#[derive(Debug, Clone, Default, PartialEq)]
pub(crate) struct FeatureWord {
    /// Counts the answers, so that the same answer twice is still heard.
    pub(crate) serial: u64,
    /// `disabledFeatures` as the answer had it.
    pub(crate) disabled: Option<Value>,
}

pub(crate) struct EngineSwitch {
    folder: PathBuf,
    profile: Profile,
    preferences: watch::Receiver<Preferences>,
    server: Mutex<ServerFeatures>,
    /// Counts the changes of the server's word, for whoever follows the choice.
    server_changes: watch::Sender<u64>,
}

impl EngineSwitch {
    /// Reads what an earlier daemon kept in `folder`. Blocking.
    pub(crate) fn open(
        folder: &Path,
        profile: Profile,
        preferences: watch::Receiver<Preferences>,
    ) -> Self {
        Self {
            folder: folder.to_owned(),
            profile,
            preferences,
            server: Mutex::new(load(folder).unwrap_or_default()),
            server_changes: watch::channel(0).0,
        }
    }

    /// What can change [`choice`](Self::choice): the preferences, and the server's word.
    pub(crate) fn changes(&self) -> (watch::Receiver<Preferences>, watch::Receiver<u64>) {
        (self.preferences.clone(), self.server_changes.subscribe())
    }

    fn lock(&self) -> MutexGuard<'_, ServerFeatures> {
        self.server.lock().unwrap_or_else(PoisonError::into_inner)
    }

    pub(crate) fn server(&self) -> ServerFeatures {
        self.lock().clone()
    }

    /// The engine a tab that starts now runs on, why, and the server's words when it decided.
    pub(crate) fn choice(&self) -> (ChatEngineChoice, Option<String>) {
        let server = self.server();
        let flag = server.is_chat_engine_off.then_some(false);
        let choice = self
            .preferences
            .borrow()
            .chat_engine
            .choose(flag, self.profile);
        let reason = (choice.reason == ChatEngineReason::Server)
            .then_some(server.chat_engine_reason)
            .flatten();
        (choice, reason)
    }

    #[cfg(test)]
    pub(crate) fn is_on(&self) -> bool {
        self.choice().0.engine == cm_model::ChatEngine::Daemon
    }

    /// What one answer of the server says; `None` leaves the state as it was. Whether it
    /// changed, in which case it is to be kept.
    pub(crate) fn heard(&self, disabled: Option<&Value>) -> Option<ServerFeatures> {
        let features = read(disabled)?;
        let mut server = self.lock();
        if *server == features {
            return None;
        }
        *server = features.clone();
        drop(server);
        self.server_changes.send_modify(|count| *count += 1);
        Some(features)
    }

    /// Keeps `features` for the next daemon. Blocking.
    pub(crate) fn keep(&self, features: &ServerFeatures) -> std::io::Result<()> {
        use std::io::Write;
        let bytes = serde_json::to_vec(features).map_err(std::io::Error::other)?;
        let mut staged = tempfile::Builder::new()
            .prefix(".server-features")
            .tempfile_in(&self.folder)?;
        staged.write_all(&bytes)?;
        staged.as_file().sync_all()?;
        staged
            .persist(self.folder.join(FILE))
            .map(drop)
            .map_err(|error| error.error)
    }
}

/// `disabledFeatures`: absent is nothing off; an object names what is; anything else is no
/// answer of the right shape.
fn read(disabled: Option<&Value>) -> Option<ServerFeatures> {
    let Some(disabled) = disabled else {
        return Some(ServerFeatures::default());
    };
    let features = disabled.as_object()?;
    let Some(engine) = features.get(CHAT_ENGINE) else {
        return Some(ServerFeatures::default());
    };
    let reason = engine
        .get("reason")
        .and_then(Value::as_str)
        .map(plain_line)
        .filter(|reason| !reason.is_empty());
    Some(ServerFeatures {
        is_chat_engine_off: true,
        chat_engine_reason: reason,
    })
}

/// The first line, without control characters, at most [`MAX_REASON_CHARS`].
fn plain_line(text: &str) -> String {
    let line = text
        .split(['\n', '\r', '\u{2028}', '\u{2029}'])
        .next()
        .unwrap_or_default();
    line.chars()
        .filter(|c| !c.is_control())
        .take(MAX_REASON_CHARS)
        .collect::<String>()
        .trim()
        .to_owned()
}

fn load(folder: &Path) -> Option<ServerFeatures> {
    use std::io::Read;
    let file = cm_platform::open_without_links(&folder.join(FILE)).ok()?;
    let mut bytes = Vec::new();
    file.take(MAX_FILE_BYTES).read_to_end(&mut bytes).ok()?;
    serde_json::from_slice(&bytes).ok()
}

/// Follows the update checks' answers for as long as the daemon runs.
pub(crate) fn follow(
    switch: std::sync::Arc<EngineSwitch>,
    mut answers: watch::Receiver<FeatureWord>,
    shutdown: tokio_util::sync::CancellationToken,
) {
    tokio::spawn(async move {
        loop {
            tokio::select! {
                () = shutdown.cancelled() => return,
                changed = answers.changed() => {
                    if changed.is_err() {
                        return;
                    }
                }
            }
            let word = answers.borrow_and_update().clone();
            if word.serial == 0 {
                continue;
            }
            let Some(features) = switch.heard(word.disabled.as_ref()) else {
                continue;
            };
            tracing::info!(
                is_off = features.is_chat_engine_off,
                "the server changed which features are off"
            );
            let kept = std::sync::Arc::clone(&switch);
            let written = tokio::task::spawn_blocking(move || kept.keep(&features)).await;
            if !matches!(written, Ok(Ok(()))) {
                tracing::warn!("could not keep which features the server turned off");
            }
        }
    });
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    fn switch(dir: &Path, preference: cm_model::ChatEnginePreference) -> EngineSwitch {
        let preferences = Preferences {
            chat_engine: preference,
            ..Preferences::default()
        };
        let (_sender, receiver) = watch::channel(preferences);
        EngineSwitch::open(dir, Profile::Dev, receiver)
    }

    #[test]
    fn only_a_known_name_turns_the_engine_off_and_a_bad_answer_changes_nothing() {
        let dir = tempfile::TempDir::new().unwrap();
        let auto = switch(dir.path(), cm_model::ChatEnginePreference::Auto);
        assert!(auto.is_on(), "development builds run the daemon's engine");
        assert!(auto.heard(Some(&json!({"somethingElse": {}}))).is_none());
        assert!(auto.is_on(), "names it does not know are passed over");
        let off = auto
            .heard(Some(&json!({"chatEngine": {"reason": "暫停\n第二行"}})))
            .unwrap();
        assert_eq!(off.chat_engine_reason.as_deref(), Some("暫停"));
        let (choice, reason) = auto.choice();
        assert_eq!(choice.reason, ChatEngineReason::Server);
        assert_eq!(reason.as_deref(), Some("暫停"));
        assert!(
            auto.heard(Some(&json!("off"))).is_none(),
            "not of the right shape"
        );
        assert!(!auto.is_on(), "a bad answer keeps the last state");
        assert!(
            auto.heard(Some(&json!({"chatEngine": {"reason": "暫停"}})))
                .is_none(),
            "the same state"
        );
        let bare = auto.heard(Some(&json!({"chatEngine": 1}))).unwrap();
        assert!(
            bare.is_chat_engine_off && bare.chat_engine_reason.is_none(),
            "off whatever its value"
        );
        auto.keep(&auto.server()).unwrap();
        let again = switch(dir.path(), cm_model::ChatEnginePreference::Daemon);
        assert!(
            !again.is_on(),
            "kept across a restart, over the person's choice"
        );
        assert!(again.heard(None).is_some());
        assert!(again.is_on(), "allowed again, the person's choice holds");
        let app = switch(dir.path(), cm_model::ChatEnginePreference::App);
        assert_eq!(app.choice().0.reason, ChatEngineReason::Preference);
    }
}
