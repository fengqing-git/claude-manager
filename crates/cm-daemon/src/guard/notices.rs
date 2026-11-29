//! Turning what the guard reports into `notice` events, at most a few at a time per folder:
//! past that, one notice says how many more there were.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::{Mutex, PoisonError};
use std::time::{Duration, Instant};

use cm_gitguard::{Item, ItemKind, Report};
use cm_model::InstanceId;
use cm_proto::{Event, Notice, NoticeCode};

use crate::events::EventBus;

/// Notices a folder may send in a row.
const BURST: f64 = 5.0;
/// How long it takes to earn one more.
const REFILL: Duration = Duration::from_secs(20);
/// Names listed in one notice; the rest are in `guard.list`.
const MAX_NAMES: usize = 8;

struct Bucket {
    tokens: f64,
    refilled: Instant,
    held: u32,
    accounts: Vec<String>,
}

impl Bucket {
    fn new(now: Instant) -> Self {
        Self {
            tokens: BURST,
            refilled: now,
            held: 0,
            accounts: Vec::new(),
        }
    }

    fn refill(&mut self, now: Instant) {
        let earned = now.duration_since(self.refilled).as_secs_f64() / REFILL.as_secs_f64();
        self.tokens = (self.tokens + earned).min(BURST);
        self.refilled = now;
    }

    fn take(&mut self) -> bool {
        if self.tokens >= 1.0 {
            self.tokens -= 1.0;
            true
        } else {
            false
        }
    }
}

pub(crate) struct Notices {
    events: EventBus,
    /// Commands such as `claude2`, mapped to their accounts.
    accounts: Mutex<BTreeMap<String, InstanceId>>,
    buckets: Mutex<BTreeMap<PathBuf, Bucket>>,
}

impl Notices {
    pub(crate) fn new(events: EventBus) -> Self {
        Self {
            events,
            accounts: Mutex::default(),
            buckets: Mutex::default(),
        }
    }

    pub(crate) fn set_accounts(&self, accounts: BTreeMap<String, InstanceId>) {
        *self.accounts.lock().unwrap_or_else(PoisonError::into_inner) = accounts;
    }

    pub(crate) fn report(&self, report: Report) {
        match report {
            // It joined an item announced moments ago.
            Report::Taken { is_new: false, .. } => {}
            Report::Taken { item, is_new: true } => {
                let notice = self.taken(&item);
                self.publish(&item.folder, notice, &item.accounts);
            }
            Report::Failed {
                folder,
                repo,
                path,
                detail,
                accounts,
            } => {
                let mut notice = Notice::new(NoticeCode::GitGuardFailed, self.instance(&accounts));
                insert(&mut notice, "folder", folder.display());
                insert(&mut notice, "repo", repo.display());
                insert(&mut notice, "path", path.display());
                insert(&mut notice, "detail", detail);
                insert(&mut notice, "account", accounts.join(", "));
                self.publish(&folder, notice, &accounts);
            }
        }
    }

    /// Says how many notices were held back, once a folder may send one again.
    pub(crate) fn flush(&self) {
        let now = Instant::now();
        let mut held = Vec::new();
        {
            let mut buckets = self.buckets.lock().unwrap_or_else(PoisonError::into_inner);
            for (folder, bucket) in buckets.iter_mut() {
                bucket.refill(now);
                if bucket.held > 0 && bucket.take() {
                    held.push((folder.clone(), bucket.held, bucket.accounts.clone()));
                    bucket.held = 0;
                }
            }
        }
        for (folder, count, accounts) in held {
            let mut notice = Notice::new(NoticeCode::GitGuardThrottled, self.instance(&accounts));
            insert(&mut notice, "folder", folder.display());
            insert(&mut notice, "count", count);
            insert(&mut notice, "account", accounts.join(", "));
            self.events.publish(Event::Notice(notice));
        }
    }

    fn publish(&self, folder: &Path, notice: Notice, accounts: &[String]) {
        let now = Instant::now();
        let is_allowed = {
            let mut buckets = self.buckets.lock().unwrap_or_else(PoisonError::into_inner);
            let bucket = buckets
                .entry(folder.to_owned())
                .or_insert_with(|| Bucket::new(now));
            bucket.refill(now);
            let is_allowed = bucket.take();
            if !is_allowed {
                bucket.held += 1;
                bucket.accounts = accounts.to_vec();
            }
            is_allowed
        };
        if is_allowed {
            self.events.publish(Event::Notice(notice));
        }
    }

    /// The account when exactly one could change the folder.
    fn instance(&self, accounts: &[String]) -> Option<InstanceId> {
        let [account] = accounts else {
            return None;
        };
        self.accounts
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .get(account)
            .copied()
    }

    fn taken(&self, item: &Item) -> Notice {
        let (code, list) = match item.kind {
            ItemKind::Config => (NoticeCode::GitConfigReverted, "keys"),
            ItemKind::Hook => (NoticeCode::GitHookQuarantined, "hooks"),
            ItemKind::Link => (NoticeCode::GitLinkQuarantined, "target"),
        };
        let mut notice = Notice::new(code, self.instance(&item.accounts));
        insert(&mut notice, "id", &item.id);
        insert(&mut notice, "folder", item.folder.display());
        insert(&mut notice, "repo", item.repo.display());
        insert(&mut notice, "path", item.path.display());
        insert(&mut notice, list, names(&item.details));
        insert(&mut notice, "account", item.accounts.join(", "));
        notice
    }
}

fn insert(notice: &mut Notice, key: &str, value: impl std::fmt::Display) {
    notice.params.insert(key.to_owned(), value.to_string());
}

fn names(details: &[String]) -> String {
    let mut shown: Vec<&str> = details.iter().take(MAX_NAMES).map(String::as_str).collect();
    if details.len() > MAX_NAMES {
        shown.push("…");
    }
    shown.join(", ")
}

#[cfg(test)]
mod tests {
    use cm_gitguard::ItemState;
    use jiff::Timestamp;

    use super::*;

    fn item(id: u32) -> Item {
        Item {
            id: id.to_string(),
            time: Timestamp::UNIX_EPOCH,
            kind: ItemKind::Hook,
            folder: PathBuf::from("/Users/me/Dev"),
            repo: PathBuf::from("/Users/me/Dev/app"),
            path: PathBuf::from("/Users/me/Dev/app/.git/hooks"),
            details: vec!["pre-commit".to_owned()],
            accounts: vec!["claude2".to_owned()],
            state: ItemState::Quarantined,
            restorable: true,
        }
    }

    fn received(receiver: &mut tokio::sync::broadcast::Receiver<Event>) -> Vec<Notice> {
        let mut found = Vec::new();
        while let Ok(event) = receiver.try_recv() {
            if let Event::Notice(notice) = event {
                found.push(notice);
            }
        }
        found
    }

    #[test]
    fn announces_items_with_what_restore_needs_and_holds_back_floods() {
        let events = EventBus::new();
        let mut receiver = events.subscribe();
        let notices = Notices::new(events);
        let account = InstanceId::generate();
        notices.set_accounts(BTreeMap::from([("claude2".to_owned(), account)]));
        for id in 1..=8 {
            notices.report(Report::Taken {
                item: item(id),
                is_new: true,
            });
        }
        notices.report(Report::Taken {
            item: item(9),
            is_new: false,
        });
        let sent = received(&mut receiver);
        assert_eq!(sent.len(), 5);
        let first = &sent[0];
        assert_eq!(first.code, NoticeCode::GitHookQuarantined);
        assert_eq!(first.instance, Some(account));
        assert_eq!(first.params["id"], "1");
        assert_eq!(first.params["hooks"], "pre-commit");
        assert_eq!(first.params["repo"], "/Users/me/Dev/app");
        assert_eq!(first.params["account"], "claude2");

        // Room for one more comes back over time; the flush then reports the rest.
        {
            let mut buckets = notices.buckets.lock().unwrap();
            let bucket = buckets.get_mut(Path::new("/Users/me/Dev")).unwrap();
            bucket.refilled -= REFILL;
        }
        notices.flush();
        let sent = received(&mut receiver);
        assert_eq!(sent.len(), 1);
        assert_eq!(sent[0].code, NoticeCode::GitGuardThrottled);
        assert_eq!(sent[0].params["count"], "3");
    }
}
