//! The accounts as cards name them, and those that have to sign in to Claude again.

use std::collections::HashMap;
use std::sync::Arc;

use cm_model::{Instance, InstanceId};
use cm_proto::{DeskNoticeAccount, DeskNoticeEnd, Event, InstanceStatus, InstanceView};
use jiff::Timestamp;

use crate::desk_notices::card::Owner;
use crate::desk_notices::chats::{sign_in, sign_in_id};
use crate::desk_notices::{NoticeWindow, text};

/// Who an account was signed in as, and whether that ended.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
struct SignedIn {
    name: Option<String>,
    has_ended: bool,
}

pub(super) struct Follower {
    window: Arc<NoticeWindow>,
    named: HashMap<InstanceId, DeskNoticeAccount>,
    signed_in: HashMap<InstanceId, SignedIn>,
}

impl Follower {
    pub(super) fn new(window: Arc<NoticeWindow>) -> Self {
        Self {
            window,
            named: HashMap::new(),
            signed_in: HashMap::new(),
        }
    }

    /// Every account as it is now: as the daemon starts, and after events were missed.
    pub(super) fn all(&mut self, views: &[InstanceView]) {
        self.named = views
            .iter()
            .map(|view| (view.instance.id, named(&view.instance)))
            .collect();
        self.call();
        let gone: Vec<InstanceId> = self
            .signed_in
            .keys()
            .filter(|id| !self.named.contains_key(id))
            .copied()
            .collect();
        for id in gone {
            self.removed(id);
        }
        for view in views {
            self.status(view.instance.id, &view.status);
        }
    }

    pub(super) fn hear(&mut self, event: &Event) {
        match event {
            Event::InstanceChanged(view) => {
                self.named.insert(view.instance.id, named(&view.instance));
                self.call();
                self.status(view.instance.id, &view.status);
            }
            Event::InstanceStatus(changed) => self.status(changed.instance, &changed.status),
            Event::InstanceRemoved(removed) => {
                self.named.remove(&removed.id);
                self.call();
                self.removed(removed.id);
            }
            _ => {}
        }
    }

    fn call(&self) {
        let named = self.named.clone();
        self.window.change(|stack, _| stack.call_accounts(named));
    }

    fn removed(&mut self, id: InstanceId) {
        self.signed_in.remove(&id);
        self.window.change(|stack, _| stack.over(&sign_in_id(id)));
    }

    fn status(&mut self, id: InstanceId, status: &InstanceStatus) {
        let now = SignedIn {
            name: status.signed_in_as.clone(),
            has_ended: status.sign_in_ended,
        };
        let before = self.signed_in.insert(id, now.clone()).unwrap_or_default();
        if before == now {
            return;
        }
        let owner = Owner::Account(id);
        if now.has_ended {
            let card = sign_in(id, Timestamp::now(), None);
            self.window.set(&owner, vec![card], |_| DeskNoticeEnd::Over);
        } else if now.name.is_some() {
            // Whoever said it has to, it has done so.
            self.window.change(|stack, _| stack.over(&sign_in_id(id)));
        } else {
            self.window.clear(&owner, DeskNoticeEnd::Over);
        }
    }
}

fn named(instance: &Instance) -> DeskNoticeAccount {
    DeskNoticeAccount {
        id: instance.id,
        name: text::title(instance.name.as_str()),
        color: instance.color,
        avatar: instance.avatar.clone(),
    }
}

#[cfg(test)]
#[path = "accounts_tests.rs"]
mod tests;
