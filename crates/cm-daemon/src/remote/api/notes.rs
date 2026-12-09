//! What each phone told the computer in its session that the notifications go by: the
//! conversation it shows in the foreground and its notification preferences. The sessions
//! write, the notifications read; both from the subsystem's one task.

use std::collections::{HashMap, HashSet};
use std::sync::{Mutex, MutexGuard, PoisonError};

use cm_chat_proto::ChatRef;
use cm_remote::api::{NotificationPrefs, SeenDigest, Visible};

use crate::remote::secrets::PhoneId;

/// What a notification showed a phone of a card.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Notified {
    /// The card as it was then ([`super::gate::card_digest`]).
    pub(crate) digest: [u8; 32],
    /// The notification's own words, as the phone works them out too: what an answer given on
    /// it says it showed.
    pub(crate) shown: SeenDigest,
    pub(crate) at: cm_chat_proto::Timestamp,
}

#[derive(Default)]
struct Note {
    /// Shown in the foreground while the session that said so lasts.
    visible: Visible,
    prefs: Option<NotificationPrefs>,
    /// The cards its notifications named, by conversation and card id.
    notified: HashMap<(ChatRef, String), Notified>,
}

#[derive(Default)]
pub(crate) struct Notes {
    notes: Mutex<HashMap<PhoneId, Note>>,
    /// Phones whose preferences changed since the subsystem last saved them.
    changed: Mutex<HashSet<PhoneId>>,
    /// What phones asked for beyond the first version in a `computer.get` since the subsystem
    /// last saved it, as the contract words it.
    features: Mutex<HashMap<PhoneId, Vec<String>>>,
}

impl Notes {
    fn notes(&self) -> MutexGuard<'_, HashMap<PhoneId, Note>> {
        // Plain values; whole after any panic.
        self.notes.lock().unwrap_or_else(PoisonError::into_inner)
    }

    pub(crate) fn set_visible(&self, phone: PhoneId, visible: Visible) {
        self.notes().entry(phone).or_default().visible = visible;
    }

    /// The conversation, the goal or the task it shows; nothing of one that shows none.
    pub(crate) fn visible(&self, phone: PhoneId) -> Visible {
        self.notes()
            .get(&phone)
            .map(|note| note.visible.clone())
            .unwrap_or_default()
    }

    pub(crate) fn set_prefs(&self, phone: PhoneId, prefs: NotificationPrefs) {
        self.notes().entry(phone).or_default().prefs = Some(prefs);
        self.changed
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .insert(phone);
    }

    /// What the phone said in a session since the daemon started; `None` before it did.
    pub(crate) fn prefs(&self, phone: PhoneId) -> Option<NotificationPrefs> {
        self.notes().get(&phone)?.prefs.clone()
    }

    /// What `phone` was given beyond the first version in its last `computer.get`.
    pub(crate) fn set_features(&self, phone: PhoneId, features: Vec<String>) {
        self.features
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .insert(phone, features);
    }

    /// The features phones were given since the last time, to save with their rows.
    pub(crate) fn take_features(&self) -> Vec<(PhoneId, Vec<String>)> {
        let mut features: Vec<(PhoneId, Vec<String>)> = self
            .features
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .drain()
            .collect();
        features.sort_unstable_by_key(|(phone, _)| *phone);
        features
    }

    pub(crate) fn take_changed(&self) -> Vec<PhoneId> {
        let mut changed = self.changed.lock().unwrap_or_else(PoisonError::into_inner);
        let mut phones: Vec<PhoneId> = changed.drain().collect();
        phones.sort_unstable();
        phones
    }

    pub(crate) fn notified(&self, phone: PhoneId, chat: &ChatRef, card: &str) -> Option<Notified> {
        self.notes()
            .get(&phone)?
            .notified
            .get(&(chat.clone(), card.to_owned()))
            .copied()
    }

    pub(crate) fn set_notified(
        &self,
        phone: PhoneId,
        chat: &ChatRef,
        card: &str,
        notified: Notified,
    ) {
        self.notes()
            .entry(phone)
            .or_default()
            .notified
            .insert((chat.clone(), card.to_owned()), notified);
    }

    /// Its notifications about the conversation were taken down. Opening the conversation keeps
    /// them: a phone looks at the card before it answers what its notification showed.
    pub(crate) fn clear_notified(&self, phone: PhoneId, chat: &ChatRef) {
        if let Some(note) = self.notes().get_mut(&phone) {
            note.notified.retain(|(of, _), _| of != chat);
        }
    }

    /// The session ended: it shows nothing any more.
    pub(crate) fn session_ended(&self, phone: PhoneId) {
        if let Some(note) = self.notes().get_mut(&phone) {
            note.visible = Visible::default();
        }
    }

    pub(crate) fn forget(&self, phone: PhoneId) {
        self.notes().remove(&phone);
    }
}
