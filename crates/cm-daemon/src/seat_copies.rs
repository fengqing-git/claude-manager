//! Copies of company-managed Claude seats (`docs/monitoring.md`, 「帳號副本」).
//!
//! The list of seats names, as salted hashes, every listed mailbox this user may not copy
//! (`restricted`, empty for a user the company lets copy them). An account signed in to one
//! can't be exported, and a copy file that names one can't be imported. Every account imported
//! from a copy file is watched for as long as it exists: whenever its Linux is seen signed in
//! to such a seat, or a list restricts the seat it was last seen with, it is blocked, stopped
//! and can't start here until a list no longer restricts that seat. Company deliveries are never
//! watched, and nothing is ever deleted.
//!
//! The last list is kept in the database and used until a new one replaces it, signed in to
//! Claude Manager or not. Each account's runtime reports every reading of its Linux's sign-in
//! here (`observe`); the monitoring loop carries out and saves what changed
//! (`monitoring/run/copies.rs`); the start gate, export and import read it here.

use std::collections::{BTreeSet, HashMap};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

use cm_model::InstanceId;
use cm_proto::{ApiError, ErrorCode};
use cm_store::{CopyCheckRecord, CopyRestrictionsRecord};
use tokio::sync::Notify;

use crate::monitoring::{normalize_seat, seat_hash};

/// The seats this user may not copy, as the server listed them.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub(crate) struct Restricted {
    salt: String,
    hashes: BTreeSet<String>,
}

impl Restricted {
    /// `hashes` are lowercase, made with `salt` as the server sent it (lowercase too).
    pub(crate) fn new(salt: String, hashes: BTreeSet<String>) -> Self {
        Self { salt, hashes }
    }

    pub(crate) fn contains(&self, email: &str) -> bool {
        !self.hashes.is_empty() && self.hashes.contains(&seat_hash(&self.salt, email))
    }

    fn record(&self) -> CopyRestrictionsRecord {
        CopyRestrictionsRecord {
            salt: self.salt.clone(),
            hashes: self.hashes.iter().cloned().collect(),
        }
    }
}

impl From<CopyRestrictionsRecord> for Restricted {
    fn from(record: CopyRestrictionsRecord) -> Self {
        Self::new(record.salt, record.hashes.into_iter().collect())
    }
}

/// Where an account imported from a copy file stands.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Check {
    /// It may start; `email` is the address last seen in its Linux (or that the copy named),
    /// `None` while nobody is signed in.
    Watching { email: Option<String> },
    /// It holds the seat `email` and can't start until a list no longer restricts it.
    Blocked { email: String },
}

impl Check {
    fn from_record(record: CopyCheckRecord) -> (InstanceId, Self) {
        match record {
            CopyCheckRecord::Watching { instance, email } => (instance, Self::Watching { email }),
            CopyCheckRecord::Blocked { instance, email } => (instance, Self::Blocked { email }),
        }
    }

    fn record(&self, instance: InstanceId) -> CopyCheckRecord {
        match self {
            Self::Watching { email } => CopyCheckRecord::Watching {
                instance,
                email: email.clone(),
            },
            Self::Blocked { email } => CopyCheckRecord::Blocked {
                instance,
                email: email.clone(),
            },
        }
    }

    fn is_blocked(&self) -> bool {
        matches!(self, Self::Blocked { .. })
    }

    /// Brings the check in line with `restricted`; an unknown list changes nothing.
    fn settle(&mut self, restricted: Option<&Restricted>) {
        let Some(restricted) = restricted else {
            return;
        };
        match self {
            Self::Watching { email: Some(email) } if restricted.contains(email) => {
                *self = Self::Blocked {
                    email: email.clone(),
                };
            }
            Self::Blocked { email } if !restricted.contains(email) => {
                *self = Self::Watching {
                    email: Some(email.clone()),
                };
            }
            _ => {}
        }
    }

    /// The second sign-in blocks a copy as the first does.
    fn settle_second(&mut self, second: Option<&String>, restricted: Option<&Restricted>) {
        if let (Self::Watching { .. }, Some(second), Some(restricted)) =
            (&*self, second, restricted)
            && restricted.contains(second)
        {
            *self = Self::Blocked {
                email: second.clone(),
            };
        }
    }
}

struct Watch {
    check: Check,
    /// What the database holds, as far as known.
    saved: Option<Check>,
}

#[derive(Default)]
pub(crate) struct SeatCopies {
    inner: Mutex<Inner>,
    /// Woken when there is something for the monitoring loop to carry out or save.
    changed: Notify,
}

#[derive(Default)]
struct Inner {
    /// The last list; `None` until one was ever fetched here, and then nothing is restricted.
    restricted: Option<Arc<Restricted>>,
    /// Counts the lists that replaced the one loaded; the database holds the one numbered
    /// `saved_list`.
    list: u64,
    saved_list: u64,
    /// What each account's Linux was read to be signed in with during this run, normalized;
    /// `None`: nobody.
    observed: HashMap<InstanceId, Option<String>>,
    /// The sign-ins the sealed monitoring state kept, for accounts not read during this run.
    remembered: HashMap<InstanceId, String>,
    /// The account Claude Code is signed in with in its second place (`docs/engines.md`), where
    /// there is one: a copy holds that sign-in too.
    seconds: HashMap<InstanceId, String>,
    /// The accounts imported from a copy file.
    watched: HashMap<InstanceId, Watch>,
}

impl Inner {
    fn last_signed_in(&self, id: InstanceId) -> Option<&String> {
        match self.observed.get(&id) {
            Some(observed) => observed.as_ref(),
            None => self.remembered.get(&id),
        }
    }

    fn settle_all(&mut self) {
        let restricted = self.restricted.as_deref();
        for (id, watch) in &mut self.watched {
            watch.check.settle(restricted);
            watch.check.settle_second(self.seconds.get(id), restricted);
        }
    }

    /// Records what Linux's reader said, settling a watched account; whether it was blocked
    /// just now.
    fn observe(&mut self, id: InstanceId, email: Option<String>) -> bool {
        let restricted = self.restricted.as_deref();
        let is_blocked = self.watched.get_mut(&id).is_some_and(|watch| {
            if let Check::Watching { email: last } = &mut watch.check {
                last.clone_from(&email);
            }
            let was_blocked = watch.check.is_blocked();
            watch.check.settle(restricted);
            watch.check.settle_second(self.seconds.get(&id), restricted);
            !was_blocked && watch.check.is_blocked()
        });
        self.observed.insert(id, email);
        is_blocked
    }

    /// As [`Inner::observe`], of the second place.
    fn observe_second(&mut self, id: InstanceId, email: Option<String>) -> bool {
        match email {
            Some(email) => self.seconds.insert(id, email),
            None => self.seconds.remove(&id),
        };
        let restricted = self.restricted.as_deref();
        self.watched.get_mut(&id).is_some_and(|watch| {
            let was_blocked = watch.check.is_blocked();
            watch.check.settle_second(self.seconds.get(&id), restricted);
            !was_blocked && watch.check.is_blocked()
        })
    }
}

impl SeatCopies {
    fn lock(&self) -> MutexGuard<'_, Inner> {
        self.inner.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Whether the address is a seat this user may not copy, as far as is known.
    pub(crate) fn is_restricted(&self, email: &str) -> bool {
        self.lock()
            .restricted
            .as_ref()
            .is_some_and(|restricted| restricted.contains(email))
    }

    /// The list as known now, for work that runs apart from the daemon's threads.
    pub(crate) fn restricted(&self) -> Option<Arc<Restricted>> {
        self.lock().restricted.clone()
    }

    /// What the database holds, at startup.
    pub(crate) fn load(
        &self,
        records: Vec<CopyCheckRecord>,
        restricted: Option<CopyRestrictionsRecord>,
    ) {
        let mut inner = self.lock();
        inner.restricted = restricted.map(|record| Arc::new(Restricted::from(record)));
        for record in records {
            let (id, check) = Check::from_record(record);
            let saved = Some(check.clone());
            inner.watched.insert(id, Watch { check, saved });
        }
        // The list kept may restrict what an account was last seen with.
        inner.settle_all();
        drop(inner);
        self.changed.notify_one();
    }

    /// A list arrived and replaces the last one; whether anything changed.
    pub(crate) fn set_restricted(&self, restricted: Restricted) -> bool {
        let mut inner = self.lock();
        if inner.restricted.as_deref() == Some(&restricted) {
            return false;
        }
        inner.restricted = Some(Arc::new(restricted));
        inner.list += 1;
        inner.settle_all();
        drop(inner);
        self.changed.notify_one();
        true
    }

    /// The list to write to the database and its number, when the database holds another.
    pub(crate) fn unsaved_restricted(&self) -> Option<(u64, CopyRestrictionsRecord)> {
        let inner = self.lock();
        if inner.list == inner.saved_list {
            return None;
        }
        let restricted = inner.restricted.as_deref()?;
        Some((inner.list, restricted.record()))
    }

    /// The database holds the list numbered `list`.
    pub(crate) fn saved_restricted(&self, list: u64) {
        let mut inner = self.lock();
        inner.saved_list = inner.saved_list.max(list);
    }

    /// The sign-ins the sealed state of a new sign-in kept (none after a sign-out), for the
    /// accounts not read yet.
    pub(crate) fn remember(&self, signed_in: impl IntoIterator<Item = (InstanceId, String)>) {
        self.lock().remembered = signed_in.into_iter().collect();
        self.changed.notify_one();
    }

    /// Linux's reader says the account is signed in with `email`, or (`None`) to nobody. A
    /// watched account seen with a restricted seat is blocked at once.
    pub(crate) fn observe(&self, id: InstanceId, email: Option<&str>) {
        let email = email.map(normalize_seat);
        let mut inner = self.lock();
        let is_new = inner.observed.get(&id) != Some(&email);
        let is_blocked = inner.observe(id, email);
        drop(inner);
        if is_blocked {
            tracing::warn!(instance = %id, "an imported copy is signed in to a company-managed Claude seat this user may not copy; it can't start here");
        }
        if is_new || is_blocked {
            self.changed.notify_one();
        }
    }

    /// [`Self::observe`], of Claude Code's second place.
    pub(crate) fn observe_second(&self, id: InstanceId, email: Option<&str>) {
        let email = email.map(normalize_seat);
        let mut inner = self.lock();
        if inner.seconds.get(&id) == email.as_ref() {
            return;
        }
        let is_blocked = inner.observe_second(id, email);
        drop(inner);
        if is_blocked {
            tracing::warn!(instance = %id, "an imported copy holds a company-managed Claude seat this user may not copy in its second place; it can't start here");
        }
        self.changed.notify_one();
    }

    /// The Claude address the account's Linux was last seen signed in with, normalized.
    pub(crate) fn last_signed_in(&self, id: InstanceId) -> Option<String> {
        self.lock().last_signed_in(id).cloned()
    }

    /// The account may not be copied: its last sign-in is restricted, or it is blocked.
    pub(crate) fn is_account_restricted(&self, id: InstanceId) -> bool {
        let inner = self.lock();
        inner
            .watched
            .get(&id)
            .is_some_and(|watch| watch.check.is_blocked())
            || [inner.last_signed_in(id), inner.seconds.get(&id)]
                .into_iter()
                .flatten()
                .any(|email| {
                    inner
                        .restricted
                        .as_ref()
                        .is_some_and(|restricted| restricted.contains(email))
                })
    }

    pub(crate) fn is_blocked(&self, id: InstanceId) -> bool {
        self.lock()
            .watched
            .get(&id)
            .is_some_and(|watch| watch.check.is_blocked())
    }

    /// The accounts blocked now.
    pub(crate) fn blocked(&self) -> Vec<InstanceId> {
        self.lock()
            .watched
            .iter()
            .filter(|(_, watch)| watch.check.is_blocked())
            .map(|(id, _)| *id)
            .collect()
    }

    /// Whether the account may start: not while it is blocked.
    pub(crate) fn permit(&self, id: InstanceId) -> Result<(), ApiError> {
        if self.is_blocked(id) {
            return Err(refused());
        }
        Ok(())
    }

    /// The account was imported from a copy file, which named `email` (or nobody); the
    /// database records it as watched already. One watched before keeps its check.
    pub(crate) fn watch(&self, id: InstanceId, email: Option<String>) {
        let mut inner = self.lock();
        let Inner {
            restricted,
            watched,
            ..
        } = &mut *inner;
        let watch = watched.entry(id).or_insert_with(|| {
            let check = Check::Watching { email };
            let saved = Some(check.clone());
            Watch { check, saved }
        });
        watch.check.settle(restricted.as_deref());
        drop(inner);
        self.changed.notify_one();
    }

    /// The checks that differ from what the database holds.
    pub(crate) fn unsaved(&self) -> Vec<CopyCheckRecord> {
        self.lock()
            .watched
            .iter()
            .filter(|(_, watch)| watch.saved.as_ref() != Some(&watch.check))
            .map(|(id, watch)| watch.check.record(*id))
            .collect()
    }

    /// The database holds `record`.
    pub(crate) fn saved(&self, record: &CopyCheckRecord) {
        let (id, check) = Check::from_record(record.clone());
        if let Some(watch) = self.lock().watched.get_mut(&id) {
            watch.saved = Some(check);
        }
    }

    /// Waits until something may be left to carry out or save.
    pub(crate) async fn changed(&self) {
        self.changed.notified().await;
    }

    /// The account is gone.
    pub(crate) fn forget(&self, id: InstanceId) {
        let mut inner = self.lock();
        inner.observed.remove(&id);
        inner.remembered.remove(&id);
        inner.watched.remove(&id);
    }
}

/// Why the account may not be exported, imported or started here.
pub(crate) fn refused() -> ApiError {
    ApiError::new(
        ErrorCode::AccountCopyRestricted,
        "this account is signed in to a company-managed Claude account that may not be copied",
    )
}

#[cfg(test)]
#[path = "seat_copies_tests.rs"]
mod tests;
