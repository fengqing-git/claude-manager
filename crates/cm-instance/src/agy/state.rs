//! What the runtime of an account keeps about its agy: whether it is to have one, how far the
//! installation is, and whose turn it is to change something about it in Linux.

use std::future::Future;
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};

use cm_model::BuildPlace;
use tokio::sync::{Mutex, watch};

use super::{AgyInstall, AgyTools, VERSION};
use crate::error::{InstanceError, Result};

pub(crate) struct Agy {
    is_wanted: watch::Sender<bool>,
    install: watch::Sender<AgyInstall>,
    /// The boot (`Machine::generation`) that `install` is about.
    boot: AtomicU64,
    /// Goes up whenever somebody wants it looked at again now.
    asked: watch::Sender<u64>,
    /// Held by whoever looks at it or changes something in Linux, but for a release that comes in.
    turn: Arc<Mutex<()>>,
    /// Held while a release comes in.
    delivery: Arc<Mutex<()>>,
    plugin: watch::Sender<PluginState>,
}

/// What the app's plugin is to hold, and how far that is in this boot.
#[derive(Debug, Clone)]
pub(super) struct PluginState {
    /// None before anybody said so in this boot.
    pub(super) tools: Option<AgyTools>,
    pub(super) place: BuildPlace,
    /// It was written with some, or that failed.
    pub(super) is_settled: bool,
}

impl Agy {
    pub(crate) fn new(is_wanted: bool, place: BuildPlace) -> Self {
        Self {
            is_wanted: watch::Sender::new(is_wanted),
            install: watch::Sender::new(AgyInstall::Waiting),
            boot: AtomicU64::new(0),
            asked: watch::Sender::new(0),
            turn: Arc::default(),
            delivery: Arc::default(),
            plugin: watch::Sender::new(PluginState {
                tools: None,
                place,
                is_settled: false,
            }),
        }
    }

    pub(crate) fn install(&self) -> watch::Receiver<AgyInstall> {
        self.install.subscribe()
    }

    /// Whether the release this app goes with is the one in use, as far as is known here.
    pub(super) fn is_up_to_date(&self) -> bool {
        matches!(&*self.install.borrow(), AgyInstall::Ready { version } if version == VERSION)
    }

    /// The account is to have one, or somebody wants another try.
    pub(crate) fn want(&self) {
        // First: whoever starts because it is wanted now need not look twice.
        self.ask_again();
        self.is_wanted.send_replace(true);
    }

    pub(super) fn give_up(&self) {
        self.is_wanted.send_replace(false);
    }

    pub(super) fn ask_again(&self) {
        self.asked.send_modify(|count| *count += 1);
    }

    pub(super) fn wanted(&self) -> watch::Receiver<bool> {
        self.is_wanted.subscribe()
    }

    pub(super) fn asked(&self) -> watch::Receiver<u64> {
        self.asked.subscribe()
    }

    /// How far it is in the boot `generation`; a boot that is over has no say any more. A
    /// failure is always news: whoever asked for another try has to hear that it ended as the
    /// last one did.
    pub(super) fn publish(&self, generation: u64, install: AgyInstall) {
        if generation > self.boot.load(Ordering::Acquire) {
            self.forget_tools();
        }
        self.install.send_if_modified(|current| {
            let latest = self.boot.fetch_max(generation, Ordering::AcqRel);
            let is_failure = matches!(install, AgyInstall::Failed { .. });
            let is_news = generation >= latest && (is_failure || *current != install);
            if is_news {
                *current = install;
            }
            is_news
        });
    }

    pub(super) fn plugin(&self) -> watch::Receiver<PluginState> {
        self.plugin.subscribe()
    }

    pub(super) fn wants_tools(&self, tools: AgyTools) {
        self.plugin.send_modify(|plugin| plugin.tools = Some(tools));
    }

    /// Where the account's builds run from now on, whether Linux runs or not.
    pub(crate) fn builds_run_in(&self, place: BuildPlace) {
        self.plugin.send_modify(|plugin| plugin.place = place);
    }

    pub(super) fn plugin_settled(&self) {
        self.plugin.send_modify(|plugin| plugin.is_settled = true);
    }

    /// Whoever writes the plugin next says what is in it.
    pub(super) fn forget_tools(&self) {
        self.plugin.send_modify(|plugin| {
            plugin.tools = None;
            plugin.is_settled = false;
        });
    }

    /// Whoever holds this knows that no release comes in meanwhile.
    pub(super) fn delivery(&self) -> Arc<Mutex<()>> {
        Arc::clone(&self.delivery)
    }

    /// `work` once nobody else changes it, and to its end even when whoever asked gives up: a
    /// script that still runs in Linux would meet the next one.
    pub(super) async fn in_turn<T>(
        &self,
        work: impl Future<Output = Result<T>> + Send + 'static,
    ) -> Result<T>
    where
        T: Send + 'static,
    {
        let turn = Arc::clone(&self.turn);
        tokio::spawn(async move {
            let _turn = turn.lock_owned().await;
            work.await
        })
        .await
        .map_err(InstanceError::join("looking after agy"))?
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_boot_that_is_over_has_no_say_and_a_failure_is_always_told() {
        let agy = Agy::new(true, BuildPlace::Host);
        let ready = AgyInstall::Ready {
            version: VERSION.into(),
        };
        agy.publish(1, AgyInstall::Installing { percent: Some(3) });
        assert!(!agy.is_up_to_date());
        agy.publish(2, ready.clone());
        assert!(agy.is_up_to_date());
        agy.publish(1, AgyInstall::Waiting);
        assert_eq!(*agy.install().borrow(), ready);

        let failed = AgyInstall::Failed {
            detail: "offline".into(),
        };
        agy.publish(2, failed.clone());
        let mut install = agy.install();
        assert!(!install.has_changed().unwrap());
        agy.publish(2, failed);
        assert!(install.has_changed().unwrap());
        install.borrow_and_update();
        agy.publish(2, AgyInstall::Waiting);
        install.borrow_and_update();
        agy.publish(2, AgyInstall::Waiting);
        assert!(!install.has_changed().unwrap());
    }

    #[test]
    fn a_boot_begins_without_tools_and_goes_by_where_builds_run() {
        let agy = Agy::new(true, BuildPlace::Host);
        let plugin = agy.plugin();
        agy.publish(1, AgyInstall::Waiting);
        agy.wants_tools(AgyTools::default());
        agy.plugin_settled();
        agy.publish(1, AgyInstall::Installing { percent: None });
        assert!(plugin.borrow().tools.is_some() && plugin.borrow().is_settled);
        agy.builds_run_in(BuildPlace::Linux);
        agy.publish(2, AgyInstall::Waiting);
        let now = plugin.borrow().clone();
        assert!(now.tools.is_none() && !now.is_settled);
        assert_eq!(now.place, BuildPlace::Linux);
    }
}
