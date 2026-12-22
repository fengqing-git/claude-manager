//! What the person put away that still needs them, kept across starts of the daemon: an update
//! brings no card back that they had put away.

use std::collections::BTreeMap;

use cm_proto::{CrewDueStage, DeskNoticeReminder};
use jiff::{SignedDuration, Timestamp};
use serde::{Deserialize, Serialize};

/// Ids kept, the latest.
const MAX_KEPT: usize = 500;
const KEPT_FOR: SignedDuration = SignedDuration::from_hours(30 * 24);

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
struct Since {
    at: Timestamp,
    /// The reminder it was put away with: another one brings it back.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    reminder: Option<String>,
}

#[derive(Debug, Default)]
pub(super) struct PutAway {
    ids: BTreeMap<String, Since>,
    is_changed: bool,
}

fn named(reminder: Option<DeskNoticeReminder>) -> Option<String> {
    reminder.map(|reminder| match reminder {
        DeskNoticeReminder::Due { stage, .. } => match stage {
            CrewDueStage::Soon => "soon".to_owned(),
            CrewDueStage::Overdue => "overdue".to_owned(),
        },
        DeskNoticeReminder::Waited { minutes } => minutes.to_string(),
    })
}

impl PutAway {
    /// What an earlier daemon kept; what was put away meanwhile stays too.
    pub(super) fn restore(&mut self, kept: &str) {
        match serde_json::from_str::<BTreeMap<String, Since>>(kept) {
            Ok(mut ids) => {
                ids.append(&mut self.ids);
                self.ids = ids;
            }
            Err(error) => {
                tracing::warn!(%error, "could not read which notices were put away");
            }
        }
    }

    pub(super) fn add(&mut self, id: &str, reminder: Option<DeskNoticeReminder>, at: Timestamp) {
        let reminder = named(reminder);
        self.ids.insert(id.to_owned(), Since { at, reminder });
        self.ids.retain(|_, since| since.at + KEPT_FOR > at);
        while self.ids.len() > MAX_KEPT {
            let oldest = self.ids.iter().min_by_key(|(_, since)| since.at);
            let Some(oldest) = oldest.map(|(id, _)| id.clone()) else {
                break;
            };
            self.ids.remove(&oldest);
        }
        self.is_changed = true;
    }

    /// It is over: should it come again, it is news.
    pub(super) fn forget(&mut self, id: &str) {
        self.is_changed |= self.ids.remove(id).is_some();
    }

    /// All that `is_over` says are.
    pub(super) fn forget_all(&mut self, is_over: impl Fn(&str) -> bool) {
        let before = self.ids.len();
        self.ids.retain(|id, _| !is_over(id));
        self.is_changed |= self.ids.len() != before;
    }

    pub(super) fn holds(&self, id: &str, reminder: Option<DeskNoticeReminder>) -> bool {
        self.ids
            .get(id)
            .is_some_and(|since| since.reminder == named(reminder))
    }

    pub(super) fn is_changed(&self) -> bool {
        self.is_changed
    }

    /// What is to be kept, when that changed since the last time.
    pub(super) fn take_changed(&mut self) -> Option<String> {
        if !std::mem::take(&mut self.is_changed) {
            return None;
        }
        serde_json::to_string(&self.ids).ok()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn at(hours: i64) -> Timestamp {
        Timestamp::UNIX_EPOCH + SignedDuration::from_hours(hours)
    }

    fn waited(minutes: u32) -> Option<DeskNoticeReminder> {
        Some(DeskNoticeReminder::Waited { minutes })
    }

    #[test]
    fn stays_put_away_until_another_reminder() {
        let mut kept = PutAway::default();
        kept.add("a", None, at(1));
        assert!(kept.holds("a", None) && !kept.holds("b", None));
        assert!(!kept.holds("a", waited(10)));
        kept.add("a", waited(10), at(2));
        assert!(kept.holds("a", waited(10)) && !kept.holds("a", waited(60)));
    }

    #[test]
    fn the_next_daemon_knows_it() {
        let mut kept = PutAway::default();
        assert_eq!(kept.take_changed(), None);
        kept.add("a", waited(10), at(1));
        kept.add("b", None, at(1));
        let json = kept.take_changed().unwrap();
        assert_eq!(kept.take_changed(), None);

        let mut next = PutAway::default();
        next.add("c", None, at(2));
        next.restore(&json);
        assert!(next.holds("a", waited(10)) && next.holds("b", None) && next.holds("c", None));
        next.forget("b");
        assert!(!next.holds("b", None));
        next.restore("not json");
        assert!(next.holds("a", waited(10)));
    }

    #[test]
    fn what_is_over_goes_at_once_and_is_kept_so() {
        let mut kept = PutAway::default();
        kept.add("a", None, at(1));
        kept.add("b", None, at(1));
        kept.take_changed();
        kept.forget_all(|id| id == "c");
        assert_eq!(kept.take_changed(), None, "there was none of it");
        kept.forget_all(|id| id == "a");
        assert!(!kept.holds("a", None) && kept.holds("b", None));
        assert!(kept.take_changed().is_some());
    }

    #[test]
    fn old_ones_and_too_many_go() {
        let mut kept = PutAway::default();
        kept.add("old", None, at(0));
        kept.add("new", None, at(30 * 24 + 1));
        assert!(!kept.holds("old", None) && kept.holds("new", None));
        for number in 0..MAX_KEPT {
            let later = at(30 * 24 + 2) + SignedDuration::from_secs(number as i64);
            kept.add(&number.to_string(), None, later);
        }
        assert!(!kept.holds("new", None));
        assert!(kept.holds("0", None));
    }
}
