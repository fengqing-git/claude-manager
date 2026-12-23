//! Plugins run only while someone is signed in to Claude Manager (`docs/plugins.md`): signing
//! out, the server ending the sign-in, or someone else signing in stops every plugin; signing in
//! starts again those that are on and checks for updates. Switches, data and accounts stay as
//! they are. A server out of reach signs nobody out, so it stops nothing; the blocklist applies
//! either way.

use std::sync::Arc;
use std::sync::atomic::Ordering;
use std::time::Duration;

use cm_proto::PluginGrantEnd;
use tokio::sync::watch;

use super::ports::RunState;
use super::service::Installer;

/// How long the check a sign-in starts waits for the store to open.
const OPENS_WITHIN: Duration = Duration::from_secs(60);

/// Who is signed in, as `Auth::signed_in_user` says: nobody, or someone the server may not have
/// named yet.
pub(crate) type SignedIn = Option<Option<String>>;

/// What a change of who is signed in does to the plugins.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Turn {
    Nothing,
    Start,
    Stop,
    /// Someone else signed in: what ran for the one before stops, then starts for them.
    Restart,
}

/// Whom plugins last ran for.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Member {
    signed_in: bool,
    /// Who, once the server named them.
    known: Option<String>,
}

impl Member {
    pub(crate) fn new(now: &SignedIn) -> Self {
        Self {
            signed_in: now.is_some(),
            known: now.clone().flatten(),
        }
    }

    /// What `now` changes. Only someone named and different counts as someone else: the server
    /// naming whoever signed in changes nothing.
    pub(crate) fn turn(&mut self, now: SignedIn) -> Turn {
        let Some(who) = now else {
            let was_signed_in = self.signed_in;
            *self = Self::new(&None);
            return if was_signed_in {
                Turn::Stop
            } else {
                Turn::Nothing
            };
        };
        let turn = if !self.signed_in {
            Turn::Start
        } else if who.is_some() && self.known.is_some() && who != self.known {
            Turn::Restart
        } else {
            Turn::Nothing
        };
        self.signed_in = true;
        if who.is_some() {
            self.known = who;
        }
        turn
    }
}

impl Installer {
    /// Someone signed in: the plugins that are on start and updates are checked for, as at a
    /// start.
    pub(crate) async fn sign_in(&self) {
        if self.signed_in.swap(true, Ordering::SeqCst) {
            return;
        }
        let records = self.read(|state| state.plugins.clone());
        for record in records {
            // An install or update under way starts the plugin itself as it ends.
            if self.is_working(&record.slug) {
                continue;
            }
            let _lock = self.lock(&record.slug).await;
            let Some(record) = self.read(|state| state.record(&record.id).cloned()) else {
                continue;
            };
            self.start_if_stopped(&record).await;
            let runs = self
                .runner
                .status(&record.id)
                .is_some_and(|status| status.state != RunState::Stopped);
            if runs && record.trial && record.previous.is_some() {
                self.on_trial(&record.id, record.current);
            }
        }
        self.changed();
        let (store, installer) = (Arc::clone(&self.store), self.weak());
        tokio::spawn(async move {
            // To someone new here the store is closed until the server has said it is open.
            let _ = tokio::time::timeout(OPENS_WITHIN, store.opened()).await;
            if let Some(installer) = installer.upgrade() {
                installer.update_all().await;
            }
        });
    }

    /// Nobody is signed in any more, or someone else is about to be: every plugin stops.
    pub(crate) async fn sign_out(&self) {
        if !self.signed_in.swap(false, Ordering::SeqCst) {
            return;
        }
        // At once: a plugin that is being changed stops only once that is done.
        self.runner.sign_out();
        // Plugins loaded from folders wait for developer mode, which goes off with the person
        // (`plugins/dev`), to let them run again: whoever signs in next does not start them.
        self.set_folders_allowed(false);
        let records = self.read(|state| state.plugins.clone());
        let mut busy = Vec::new();
        for record in records {
            match self.try_lock(&record.slug) {
                Some(_lock) => {
                    let why = PluginGrantEnd::SignedOut;
                    self.runner.stop(&record.id, why).await;
                }
                None => busy.push(record),
            }
        }
        // A change under way, such as turning one on, ends first; what it started stops then.
        if let Some(installer) = self.me().filter(|_| !busy.is_empty()) {
            tokio::spawn(async move {
                for record in busy {
                    let _lock = installer.lock(&record.slug).await;
                    if !installer.may_run() {
                        let why = PluginGrantEnd::SignedOut;
                        installer.runner.stop(&record.id, why).await;
                    }
                }
                installer.changed();
            });
        }
        self.changed();
    }

    /// Follows who is signed in until `changes`, which ticks with every change of the sign-in's
    /// status, ends; `who` says who is signed in now.
    pub(super) async fn follow_members(
        self: Arc<Self>,
        mut changes: watch::Receiver<u64>,
        mut member: Member,
        who: impl Fn() -> SignedIn + Send,
    ) {
        while changes.changed().await.is_ok() {
            match member.turn(who()) {
                Turn::Nothing => {}
                Turn::Start => self.sign_in().await,
                Turn::Stop => self.sign_out().await,
                Turn::Restart => {
                    self.sign_out().await;
                    self.sign_in().await;
                }
            }
        }
    }
}

#[cfg(test)]
#[path = "members_tests.rs"]
mod tests;
