//! The loop's side of copies of company-managed seats (`crate::seat_copies`): it hands every
//! list to the shared state, keeps each account's last Claude sign-in in the sealed state, and
//! carries out what changed: the database learns of every check and of the list, and a blocked
//! account that runs is stopped, after its block is saved. Nothing is deleted.

use std::sync::Arc;

use cm_model::InstanceId;
use cm_proto::{ErrorCode, Event, Notice, NoticeCode};
use tokio::time::Instant;

use super::{Done, Monitor};
use crate::daemon::Daemon;
use crate::monitoring::list::Mailboxes;

impl Monitor {
    /// The state was loaded for a new sign-in, or forgotten with the last one: the sign-ins
    /// it kept count for the accounts not read yet.
    pub(super) fn copies_signed_in(&self) {
        self.daemon
            .auth
            .copies()
            .remember(self.saved.signed_in.clone());
    }

    /// A list arrived: what it says about copies replaces the last list, unless that part of
    /// it can't be read.
    pub(super) fn copies_listed(&mut self, mailboxes: &Mailboxes) {
        if let Some(restricted) = mailboxes.copy_restrictions() {
            self.daemon.auth.copies().set_restricted(restricted);
        }
    }

    /// Keeps the account's last sign-in, as its Linux's reader last said, in the sealed state.
    pub(super) fn copies_seen(&mut self, id: InstanceId) {
        if !self.is_signed_in {
            return;
        }
        match self.daemon.auth.copies().last_signed_in(id) {
            Some(email) => {
                if self.saved.signed_in.get(&id) != Some(&email) {
                    self.saved.signed_in.insert(id, email);
                    self.is_dirty = true;
                }
            }
            None => {
                if self.saved.signed_in.remove(&id).is_some() {
                    self.is_dirty = true;
                }
            }
        }
    }

    /// What is known about copies changed: every account shows it, and it is carried out.
    pub(super) fn copies_changed(&mut self) {
        let ids: Vec<InstanceId> = self.accounts.keys().copied().collect();
        for id in ids {
            self.copies_seen(id);
            self.show_copy(id);
        }
        self.carry_out_copies();
    }

    /// Tells the account's status what holds for copying it, when that changed.
    pub(super) fn show_copy(&mut self, id: InstanceId) {
        let copy = self.copy_flags(id);
        let Some(live) = self.accounts.get_mut(&id) else {
            return;
        };
        if live.copy != copy {
            live.copy = copy;
            if let Some(handle) = self.daemon.instances.get(id) {
                handle.set_copy(copy.0, copy.1);
            }
        }
    }

    /// Saves what the database doesn't hold yet, then stops every blocked account that runs;
    /// one pass at a time, another right after when more came meanwhile.
    pub(super) fn carry_out_copies(&mut self) {
        if self.copies.is_carrying_out {
            self.copies.is_due = true;
            return;
        }
        let copies = self.daemon.auth.copies();
        let has_work = !copies.unsaved().is_empty()
            || copies.unsaved_restricted().is_some()
            || !copies.blocked().is_empty();
        if !has_work {
            return;
        }
        self.copies.is_carrying_out = true;
        self.copies.retry = None;
        let (daemon, done) = (Arc::clone(&self.daemon), self.done.clone());
        tokio::spawn(async move {
            let is_saved = save(&daemon).await;
            for id in daemon.auth.copies().blocked() {
                stop_blocked(&daemon, id).await;
            }
            let _ = done.send(Done::CopiesCarriedOut { is_saved });
        });
    }

    pub(super) fn copies_carried_out(&mut self, is_saved: bool) {
        self.copies.is_carrying_out = false;
        if !is_saved {
            self.copies.retry = Some(Instant::now() + self.retry);
        }
        if std::mem::take(&mut self.copies.is_due) {
            self.carry_out_copies();
        }
    }

    /// Tries again to save what couldn't be.
    pub(super) fn retry_copies(&mut self) {
        if self
            .copies
            .retry
            .is_some_and(|retry| Instant::now() >= retry)
        {
            self.carry_out_copies();
        }
    }

    /// Whether the account may not be copied and whether it is a blocked copy, for its status.
    pub(super) fn copy_flags(&self, id: InstanceId) -> (bool, bool) {
        let copies = self.daemon.auth.copies();
        (copies.is_account_restricted(id), copies.is_blocked(id))
    }

    pub(super) fn copies_forget(&mut self, id: InstanceId) {
        self.daemon.auth.copies().forget(id);
        if self.saved.signed_in.remove(&id).is_some() {
            self.is_dirty = true;
        }
    }
}

/// Where carrying out copies stands.
#[derive(Default)]
pub(super) struct CopyLoop {
    is_carrying_out: bool,
    /// More changed while a pass was under way.
    is_due: bool,
    /// When to try saving again after a failure.
    retry: Option<Instant>,
}

/// Writes the list and every check that changed, each as it is when written; whether all
/// of it was.
async fn save(daemon: &Daemon) -> bool {
    let auth = Arc::clone(&daemon.auth);
    let saved = daemon
        .store
        .call(move |store| {
            let copies = auth.copies();
            if let Some((list, record)) = copies.unsaved_restricted() {
                store.save_copy_restrictions(&record)?;
                copies.saved_restricted(list);
            }
            for record in copies.unsaved() {
                store.save_copy_check(&record)?;
                copies.saved(&record);
            }
            Ok(())
        })
        .await;
    if let Err(error) = &saved {
        tracing::warn!(code = %error.code, "could not save the imported copies' checks or the list of seats that may not be copied; trying again");
    }
    saved.is_ok()
}

/// Stops a blocked copy that runs, and closes its browser, as signing out does; its
/// sessions and the App are told why.
async fn stop_blocked(daemon: &Daemon, id: InstanceId) {
    let lock = daemon.instance_update_lock(id);
    let _guard = lock.lock().await;
    let Some(handle) = daemon.instances.get(id) else {
        return;
    };
    let is_running = handle.with_status(|status| status.state.is_active());
    let is_browsing = daemon.browsers.is_active(id).await;
    if !daemon.auth.copies().is_blocked(id) || !(is_running || is_browsing) {
        return;
    }
    tracing::warn!(instance = %id, "stopping an imported copy that holds a company-managed Claude seat this user may not copy");
    let mut notice = Notice::new(NoticeCode::AccessEnded, Some(id));
    notice.params.insert(
        "reason".to_owned(),
        ErrorCode::AccountCopyRestricted.as_str().to_owned(),
    );
    daemon.events.publish(Event::Notice(notice));
    if let Err(error) = daemon
        .browsers
        .close(id, crate::browser::CloseCause::AccessEnded)
        .await
    {
        tracing::warn!(instance = %id, code = %error.code, "could not close a blocked copy's browser");
    }
    if let Err(error) = handle.stop_because(false, NoticeCode::AccessEnded).await {
        tracing::warn!(instance = %id, code = %error.code, "could not stop a blocked copy");
    }
}
