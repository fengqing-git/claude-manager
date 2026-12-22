//! The notices as the daemon last listed them. An answer to `deskNotice.list` can arrive after
//! the event that made it old, so the newer of two is told by its epoch and revision.

use std::collections::HashSet;

use cm_proto::DeskNotices;

#[derive(Debug)]
pub(super) struct List(DeskNotices);

impl Default for List {
    /// None yet: no run of the daemon has an empty name, so any list is newer.
    fn default() -> Self {
        Self(DeskNotices {
            epoch: String::new(),
            revision: 0,
            notices: Vec::new(),
            more: 0,
            left: Vec::new(),
            is_signed_out: false,
        })
    }
}

/// What taking a list changed.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) struct Taken {
    /// A card is there that was not before.
    pub(super) has_news: bool,
}

impl List {
    /// Takes `notices`, unless something as new is here already.
    pub(super) fn take(&mut self, notices: DeskNotices) -> Option<Taken> {
        if self.0.epoch == notices.epoch && self.0.revision >= notices.revision {
            return None;
        }
        let known: HashSet<&str> = self.0.notices.iter().map(|one| one.id.as_str()).collect();
        let has_news = notices
            .notices
            .iter()
            .any(|notice| !known.contains(notice.id.as_str()));
        self.0 = notices;
        Some(Taken { has_news })
    }

    pub(super) fn get(&self) -> &DeskNotices {
        &self.0
    }

    pub(super) fn is_empty(&self) -> bool {
        self.0.notices.is_empty()
    }
}

#[cfg(test)]
pub(super) mod tests {
    use cm_proto::DeskNotice;
    use serde_json::{Value, json};

    use super::*;

    /// A card that says nothing but its id, with `more` of its fields.
    pub(in crate::notice_window) fn notice(id: &str, more: Value) -> DeskNotice {
        let mut card = json!({
            "id": id,
            "group": "needsYou",
            "at": "2026-12-12T08:00:00Z",
            "brief": {"who": "Work", "what": "Needs you"},
            "body": {"kind": "hidden"},
            "opens": {"kind": "app"},
        });
        for (field, value) in more.as_object().unwrap() {
            card[field] = value.clone();
        }
        serde_json::from_value(card).unwrap()
    }

    pub(in crate::notice_window) fn listed(
        epoch: &str,
        revision: u32,
        notices: Vec<DeskNotice>,
    ) -> DeskNotices {
        DeskNotices {
            epoch: epoch.into(),
            revision,
            notices,
            more: 0,
            left: Vec::new(),
            is_signed_out: false,
        }
    }

    fn with(epoch: &str, revision: u32, ids: &[&str]) -> DeskNotices {
        let notices = ids.iter().map(|id| notice(id, json!({}))).collect();
        listed(epoch, revision, notices)
    }

    #[test]
    fn keeps_the_newer_of_two_lists_whichever_comes_last() {
        let mut list = List::default();
        assert!(list.is_empty());
        assert!(list.take(with("a", 3, &["one", "two"])).is_some());
        assert_eq!(list.take(with("a", 2, &["one"])), None);
        assert_eq!(list.take(with("a", 3, &["one"])), None);
        assert_eq!(list.get().notices.len(), 2);
        assert!(list.take(with("a", 4, &[])).is_some());
        assert!(list.is_empty());
    }

    #[test]
    fn a_daemon_that_started_again_counts_from_the_start() {
        let mut list = List::default();
        list.take(with("a", 40, &["one"]));
        assert!(list.take(with("b", 1, &["two"])).is_some());
        assert_eq!(list.get().epoch, "b");
        assert_eq!(list.take(with("b", 1, &[])), None);
    }

    #[test]
    fn knows_a_card_that_was_not_there_before() {
        let mut list = List::default();
        let mut news = |revision: u32, ids: &[&str]| {
            let taken = list.take(with("a", revision, ids)).unwrap();
            taken.has_news
        };
        assert!(news(1, &["one"]));
        assert!(!news(2, &["one"]));
        assert!(news(3, &["one", "two"]));
        assert!(!news(4, &["two"]));
        assert!(!news(5, &[]));
        assert!(news(6, &["one"]));
    }
}
