//! Events for one plugin alone (`super::official`), unlike the daemon's, which everyone who
//! subscribes hears. Some are kept: whoever starts to listen hears those first, so it does not
//! matter whether a plugin subscribed before or after they happened, or had fallen behind.

use std::collections::BTreeMap;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

use serde::Serialize;
use tokio::sync::broadcast;

/// Room for a plugin that reads slowly. One further behind loses its subscription, and hears
/// what was kept once it subscribes again.
const CAPACITY: usize = 64;

#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct Item {
    /// The event's public name.
    pub(super) name: &'static str,
    /// What it carries, as JSON text.
    pub(super) json: Arc<str>,
}

/// Which events of one name are kept for whoever starts to listen later.
#[derive(Debug, Clone, Copy)]
pub(super) struct Keep<'a> {
    /// What it is about: it takes the place of the one kept about the same.
    pub(super) about: &'a str,
    /// How many are kept, the newest.
    pub(super) most: usize,
}

impl Keep<'_> {
    /// The newest one, whatever it is about.
    pub(super) const NEWEST: Self = Self { about: "", most: 1 };
}

/// What one plugin has been told, and who of its subscriptions hears the next.
struct Told {
    kept: Vec<(String, Item)>,
    sender: broadcast::Sender<Item>,
}

impl Default for Told {
    fn default() -> Self {
        Self {
            kept: Vec::new(),
            sender: broadcast::Sender::new(CAPACITY),
        }
    }
}

/// Every plugin's, by its id in the store.
#[derive(Default)]
pub(crate) struct News {
    plugins: Mutex<BTreeMap<String, Told>>,
}

impl News {
    fn plugins(&self) -> MutexGuard<'_, BTreeMap<String, Told>> {
        self.plugins.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Tells the plugin `plugin` that `name` happened.
    pub(super) fn tell(
        &self,
        plugin: &str,
        name: &'static str,
        keep: Keep<'_>,
        data: &impl Serialize,
    ) {
        let json = match serde_json::to_string(data) {
            Ok(json) => json.into(),
            Err(error) => {
                tracing::error!(%error, name, "could not write a plugin's event");
                return;
            }
        };
        let item = Item { name, json };
        // Kept and sent under the lock: whoever starts to listen neither misses it nor hears
        // it twice.
        let mut plugins = self.plugins();
        let told = plugins.entry(plugin.to_owned()).or_default();
        told.kept
            .retain(|(about, kept)| kept.name != name || about != keep.about);
        told.kept.push((keep.about.to_owned(), item.clone()));
        let of_name = told.kept.iter().filter(|(_, kept)| kept.name == name);
        let mut extra = of_name.count().saturating_sub(keep.most);
        told.kept.retain(|(_, kept)| {
            let goes = extra > 0 && kept.name == name;
            extra -= usize::from(goes);
            !goes
        });
        let _ = told.sender.send(item);
    }

    /// Keeps the plugin's events `name` no longer: those about `about`, or all of them.
    pub(super) fn forget(&self, plugin: &str, name: &'static str, about: Option<&str>) {
        if let Some(told) = self.plugins().get_mut(plugin) {
            told.kept.retain(|(kept_about, kept)| {
                kept.name != name || about.is_some_and(|about| about != kept_about)
            });
        }
    }

    /// Follows the plugin's events `names`, those kept first, in the order they happened.
    pub(super) fn follow(&self, plugin: &str, names: Vec<&'static str>) -> Following {
        let mut plugins = self.plugins();
        let told = plugins.entry(plugin.to_owned()).or_default();
        let kept: Vec<Item> = told
            .kept
            .iter()
            .filter(|(_, item)| names.contains(&item.name))
            .map(|(_, item)| item.clone())
            .collect();
        Following {
            kept: kept.into_iter(),
            receiver: told.sender.subscribe(),
            names,
        }
    }
}

/// The reader is too far behind.
#[derive(Debug, PartialEq, Eq)]
pub(super) struct Lagged;

pub(super) struct Following {
    names: Vec<&'static str>,
    kept: std::vec::IntoIter<Item>,
    receiver: broadcast::Receiver<Item>,
}

impl Following {
    /// The next of them; while there is none, it waits, for ever if there never will be one.
    /// Dropped before it answers, it loses nothing.
    pub(super) async fn next(&mut self) -> Result<Item, Lagged> {
        if let Some(item) = self.kept.next() {
            return Ok(item);
        }
        if self.names.is_empty() {
            return std::future::pending().await;
        }
        loop {
            match self.receiver.recv().await {
                Ok(item) if self.names.contains(&item.name) => return Ok(item),
                Ok(_) => {}
                Err(broadcast::error::RecvError::Lagged(_)) => return Err(Lagged),
                Err(broadcast::error::RecvError::Closed) => std::future::pending().await,
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use pretty_assertions::assert_eq;

    use super::*;

    const CHANGED: &str = "official.things.changed";
    const CLOSED: &str = "official.things.closed";

    /// Everything there is to hear now.
    async fn heard(following: &mut Following) -> Vec<String> {
        let mut heard = Vec::new();
        while let Ok(item) = tokio::time::timeout(Duration::from_millis(1), following.next()).await
        {
            heard.push(item.expect("in time").json.to_string());
        }
        heard
    }

    #[tokio::test(start_paused = true)]
    async fn a_listener_hears_the_newest_and_then_everything() {
        let news = News::default();
        for (plugin, name, n) in [
            ("a", CHANGED, 1),
            ("a", CHANGED, 2),
            ("a", CLOSED, 10),
            ("b", CHANGED, 20),
        ] {
            news.tell(plugin, name, Keep::NEWEST, &n);
        }
        let mut following = news.follow("a", vec![CHANGED]);
        news.tell("a", CHANGED, Keep::NEWEST, &3);
        news.tell("b", CHANGED, Keep::NEWEST, &21);
        news.tell("a", CLOSED, Keep::NEWEST, &11);
        news.tell("a", CHANGED, Keep::NEWEST, &4);
        assert_eq!(heard(&mut following).await, ["2", "3", "4"]);
        let both = &mut news.follow("a", vec![CHANGED, CLOSED]);
        assert_eq!(heard(both).await, ["11", "4"]);
        let none: [&str; 0] = [];
        assert_eq!(heard(&mut news.follow("c", vec![CHANGED])).await, none);
        assert_eq!(heard(&mut news.follow("a", vec![])).await, none);
    }

    #[tokio::test(start_paused = true)]
    async fn the_last_few_are_kept_one_about_each_thing() {
        let news = News::default();
        let tell = |about, n: u32| news.tell("a", CLOSED, Keep { about, most: 2 }, &n);
        news.tell("a", CHANGED, Keep::NEWEST, &0);
        for (about, n) in [("x", 1), ("y", 2), ("x", 3), ("z", 4)] {
            tell(about, n);
        }
        let names = || vec![CHANGED, CLOSED];
        assert_eq!(heard(&mut news.follow("a", names())).await, ["0", "3", "4"]);
        news.forget("a", CLOSED, Some("x"));
        assert_eq!(heard(&mut news.follow("a", names())).await, ["0", "4"]);
        tell("x", 5);
        news.forget("a", CLOSED, None);
        assert_eq!(heard(&mut news.follow("a", names())).await, ["0"]);
    }

    #[tokio::test]
    async fn a_listener_too_far_behind_is_told_and_hears_what_is_kept_next_time() {
        let news = News::default();
        let mut following = news.follow("a", vec![CHANGED]);
        let mut others = news.follow("a", vec![]);
        for n in 0..=CAPACITY {
            news.tell("a", CHANGED, Keep::NEWEST, &n);
        }
        assert_eq!(following.next().await, Err(Lagged));
        // Those who asked for none of it are never behind.
        assert!(
            tokio::time::timeout(Duration::from_millis(10), others.next())
                .await
                .is_err()
        );
        let again = news.follow("a", vec![CHANGED]).next().await;
        assert_eq!(
            again.map(|item| item.json.to_string()),
            Ok(CAPACITY.to_string())
        );
    }
}
