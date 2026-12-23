//! Whether the store is open to whoever is signed in (`docs/app-store.md`〈商店開不開〉): the last
//! answer the server gave for them, kept across restarts. Nobody signed in, or no answer ever, is
//! closed, and told apart from an answer that says so. While it is closed nothing of the store is
//! asked for but this and the blocklist.

use std::collections::BTreeMap;
use std::path::Path;
use std::time::Duration;

use cm_proto::{Event, StoreStatus};
use serde::{Deserialize, Serialize};
use tokio::sync::watch;
use tokio::time::Instant;

use super::{AppStore, saved};
use crate::auth::client::Call;

const FILE: &str = "status.json";
const FILE_LIMIT: u64 = 64 * 1024;
/// The people whose answers are kept.
const MAX_PEOPLE: usize = 16;
/// How long an answer stays fresh for `store.status`.
const FRESH: Duration = Duration::from_secs(60);

#[derive(Debug, Default, Serialize, Deserialize)]
struct Saved {
    /// By the person's id at the server.
    open: BTreeMap<String, bool>,
}

#[derive(Debug, Default)]
pub(super) struct StatusState {
    saved: Saved,
    /// The answer for a sign-in whose person the server hasn't named yet.
    unnamed: Option<bool>,
    asked_at: Option<Instant>,
    published: Option<StoreStatus>,
}

impl StatusState {
    pub(super) fn load(folder: &Path) -> Self {
        Self {
            saved: saved::read(&folder.join(FILE), FILE_LIMIT).unwrap_or_default(),
            ..Self::default()
        }
    }
}

#[derive(Deserialize)]
struct Answer {
    open: bool,
}

impl AppStore {
    /// What the app shows: open only to someone signed in whom the server last said it's open
    /// to.
    pub(crate) fn status(&self) -> StoreStatus {
        let answer = self.answer();
        StoreStatus {
            open: answer.unwrap_or(false),
            is_answered: answer.is_some(),
            installable: self.installable(),
        }
    }

    pub(super) fn is_open(&self) -> bool {
        self.answer().unwrap_or(false)
    }

    /// The server's last answer for whoever is signed in; `None` before it ever gave one, and
    /// with nobody signed in.
    fn answer(&self) -> Option<bool> {
        let person = self.auth.signed_in_user()?;
        let state = self.status_state();
        match person {
            Some(person) => state.saved.open.get(&person).copied(),
            None => state.unnamed,
        }
    }

    /// Whether the last answer is old enough to ask again when the app looks.
    pub(super) fn status_is_stale(&self) -> bool {
        self.status_state()
            .asked_at
            .is_none_or(|asked_at| asked_at.elapsed() >= FRESH)
    }

    /// Asks the server; without an answer the last one stays.
    pub(super) async fn refresh_status(&self) {
        let Some(person) = self.auth.signed_in_user() else {
            self.publish_status();
            return;
        };
        self.status_state().asked_at = Some(Instant::now());
        let answer = self
            .auth
            .authed_detailed(Call::get("/v1/store/status"))
            .await
            .map(|bytes| serde_json::from_slice::<Answer>(&bytes));
        match answer {
            Ok(Ok(Answer { open })) if self.auth.signed_in_user().as_ref() == Some(&person) => {
                self.remember(person.as_deref(), open).await;
            }
            Ok(Ok(_)) => {}
            Ok(Err(error)) => tracing::warn!(%error, "the store's status was not understood"),
            Err(refusal) => {
                tracing::info!(code = %refusal.error.code, "could not ask whether the store is open");
            }
        }
        self.publish_status();
    }

    /// The server answered `store_closed`: closed to this person until it says otherwise.
    pub(super) async fn closed_by_server(&self) {
        if let Some(person) = self.auth.signed_in_user() {
            self.remember(person.as_deref(), false).await;
        }
        self.publish_status();
    }

    /// A new sign-in starts without the answer of one the server hadn't named.
    pub(super) fn forget_unnamed(&self) {
        self.status_state().unnamed = None;
    }

    async fn remember(&self, person: Option<&str>, open: bool) {
        let saved = {
            let mut state = self.status_state();
            let Some(person) = person else {
                state.unnamed = Some(open);
                return;
            };
            if state.saved.open.get(person) == Some(&open) {
                return;
            }
            state.saved.open.insert(person.to_owned(), open);
            while state.saved.open.len() > MAX_PEOPLE {
                let Some(other) = state
                    .saved
                    .open
                    .keys()
                    .find(|kept| *kept != person)
                    .cloned()
                else {
                    break;
                };
                state.saved.open.remove(&other);
            }
            serde_json::to_vec(&state.saved)
        };
        match saved {
            Ok(bytes) => saved::write_bytes(self.data_dir.join(FILE), bytes).await,
            Err(error) => tracing::warn!(%error, "the store's status can't be kept"),
        }
    }

    /// Whether the store is open to whoever is signed in, as [`Self::status`] says it.
    pub(crate) fn openness(&self) -> watch::Receiver<bool> {
        self.open.subscribe()
    }

    /// Waits until the store is open to whoever is signed in, which it may never be.
    pub(crate) async fn opened(&self) {
        let mut changes = self.open.subscribe();
        // Looked up each time: the channel may still tell of the person before.
        while !self.is_open() {
            if changes.changed().await.is_err() {
                return;
            }
        }
    }

    /// Tells the app when what it shows changed.
    pub(super) fn publish_status(&self) {
        let status = self.status();
        let changed = {
            let mut state = self.status_state();
            let changed = state.published != Some(status);
            state.published = Some(status);
            changed
        };
        self.open
            .send_if_modified(|open| std::mem::replace(open, status.open) != status.open);
        if changed {
            self.events.publish(Event::StoreChanged(status));
        }
    }
}

#[cfg(all(test, feature = "fake"))]
#[path = "status_tests.rs"]
mod tests;
