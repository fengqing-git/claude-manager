//! Where proxies exit, and the time zone and language of the accounts that follow it
//! (`docs/proxies.md`〈時區與語言跟隨代理〉). The daemon finds it out itself, only through the
//! proxy and whether or not the app is open: before an account's Linux starts (`gate`), and for
//! as long as it runs (`follow`).

mod apply;
mod countries;
mod decide;
mod follow;
mod gate;
mod schedule;
mod zone_names;

use std::collections::{HashMap, HashSet};
use std::sync::{Arc, Mutex, MutexGuard, OnceLock, PoisonError, Weak};
use std::time::Duration;

use cm_instance::ExitWatch;
use cm_model::{InstanceId, ProxyId};
use cm_proto::{ApiError, Event};
use futures::FutureExt;
use futures::future::{BoxFuture, Shared};
use tokio::sync::{mpsc, watch};
use tokio::time::Instant;

use self::decide::Exit;
use self::follow::Ask;
use crate::daemon::Daemon;
use crate::errors::api;
use crate::handlers::proxies::AskedBy;
use crate::options::RegionTiming;
use crate::proxy_check::Checked;
use crate::views::instance_view;

pub(crate) use self::follow::follow;
#[cfg(test)]
pub(crate) use self::zone_names::LISTED_BY_OLD_NAMES;
pub(crate) use self::zone_names::{is_in_linux, todays_name};

/// Finds out where proxies exit, once for everybody who wants to know.
pub(crate) struct Regions {
    timing: RegionTiming,
    /// Set right after the daemon is made, before anything can start.
    daemon: OnceLock<Weak<Daemon>>,
    ways: Mutex<HashMap<ProxyId, Way>>,
    /// Counts what may let an account start that waits for its time zone.
    news: watch::Sender<u64>,
    asks: mpsc::UnboundedSender<Ask>,
    /// Until [`Regions::follow`] takes it.
    asked: Mutex<Option<mpsc::UnboundedReceiver<Ask>>>,
}

/// What is known of the way out through one proxy.
struct Way {
    /// Counts changes of the proxy's settings: what was found before one says nothing after it.
    version: u64,
    /// Tells which of the exits through these settings counts.
    exits: Arc<ExitWatch>,
    asking: Option<Asking>,
    found: Option<(Instant, Found)>,
}

type Asking = Shared<BoxFuture<'static, Result<Found, ApiError>>>;

/// Where a proxy exits, found through its settings of one moment.
#[derive(Clone)]
pub(crate) struct Found {
    proxy: ProxyId,
    version: u64,
    exit: Arc<Exit>,
}

impl Way {
    fn new(version: u64, timing: &RegionTiming) -> Self {
        Self {
            version,
            exits: Arc::new(ExitWatch::new(timing.claude_interval)),
            asking: None,
            found: None,
        }
    }
}

impl Regions {
    pub(crate) fn new(timing: RegionTiming) -> Arc<Self> {
        let (asks, asked) = mpsc::unbounded_channel();
        Arc::new(Self {
            timing,
            daemon: OnceLock::new(),
            ways: Mutex::default(),
            news: watch::Sender::new(0),
            asks,
            asked: Mutex::new(Some(asked)),
        })
    }

    pub(crate) fn bind(&self, daemon: &Arc<Daemon>) {
        let _ = self.daemon.set(Arc::downgrade(daemon));
    }

    fn daemon(&self) -> Option<Arc<Daemon>> {
        self.daemon.get().and_then(Weak::upgrade)
    }

    /// Which settings of the proxy an answer that starts now goes through.
    pub(crate) fn version(&self, proxy: ProxyId) -> u64 {
        self.ways().get(&proxy).map_or(0, |way| way.version)
    }

    /// What tells which exit counts through the settings of `version`. Once those changed it is
    /// one that nobody else has, so that nothing old settings say counts for the new ones.
    pub(crate) fn exits(&self, proxy: ProxyId, version: u64) -> Arc<ExitWatch> {
        let mut ways = self.ways();
        let way = self.way(&mut ways, proxy);
        if way.version == version {
            Arc::clone(&way.exits)
        } else {
            Arc::new(self.unsaved_exits())
        }
    }

    /// The same for settings that are not saved.
    pub(crate) fn unsaved_exits(&self) -> ExitWatch {
        ExitWatch::new(self.timing.claude_interval)
    }

    /// The proxy lets nothing through, so it may lead elsewhere once it works again.
    fn doubt(&self, proxy: ProxyId) {
        if let Some(way) = self.ways().get(&proxy) {
            way.exits.doubt();
        }
    }

    /// A test that began at `version` of the proxy's settings found its exit: it counts for
    /// every account that has the proxy, like an answer the daemon asked for.
    pub(crate) fn tested(&self, proxy: ProxyId, version: u64, found: &Checked) {
        {
            let mut ways = self.ways();
            let way = self.way(&mut ways, proxy);
            if way.version != version {
                return;
            }
            let found = Found {
                proxy,
                version,
                exit: Arc::new(Exit::of(found)),
            };
            way.found = Some((Instant::now(), found));
        }
        self.tell();
        self.look(proxy, Some(self.timing.fresh));
    }

    /// The settings of these proxies, or of what they go through, changed. The caller holds the
    /// update locks of the accounts that have them, so nothing found before is written after.
    pub(crate) fn way_changed<'a>(&self, proxies: impl IntoIterator<Item = &'a ProxyId>) {
        let mut ways = self.ways();
        for proxy in proxies {
            let way = self.way(&mut ways, *proxy);
            *way = Way::new(way.version + 1, &self.timing);
        }
        drop(ways);
        self.tell();
    }

    /// Something that may let a waiting account start: a choice, an answer, another proxy.
    pub(crate) fn tell(&self) {
        self.news.send_modify(|count| *count += 1);
    }

    /// Asks where the proxy exits soon, for all accounts that follow it, running or not. With
    /// `age`, an answer no older than that is good enough.
    pub(crate) fn look(&self, proxy: ProxyId, age: Option<Duration>) {
        let _ = self.asks.send(Ask { proxy, age });
    }

    /// [`Self::look`] after a choice of the person: what was found lately will do.
    pub(crate) fn look_lately(&self, proxy: ProxyId) {
        self.look(proxy, Some(self.timing.interval));
    }

    /// Where the proxy exits. Whoever asks meanwhile shares the answer.
    async fn find(
        self: &Arc<Self>,
        proxy: ProxyId,
        age: Option<Duration>,
    ) -> Result<Found, ApiError> {
        let asking = {
            let mut ways = self.ways();
            let way = self.way(&mut ways, proxy);
            if let (Some(age), Some((at, found))) = (age, &way.found)
                && at.elapsed() <= age
            {
                return Ok(found.clone());
            }
            match &way.asking {
                Some(asking) if asking.peek().is_none() => asking.clone(),
                _ => {
                    let asking = self.ask(proxy, way.version);
                    way.asking = Some(asking.clone());
                    asking
                }
            }
        };
        asking.await
    }

    /// Asks in a task of its own: one who stops waiting takes the answer from nobody.
    fn ask(self: &Arc<Self>, proxy: ProxyId, version: u64) -> Asking {
        let regions = Arc::clone(self);
        let task = tokio::spawn(async move {
            let answer = regions.exit_of(proxy).await.map(|exit| Found {
                proxy,
                version,
                exit: Arc::new(exit),
            });
            regions.answered(proxy, version, answer.as_ref().ok());
            answer
        });
        async move { task.await.map_err(api)? }.boxed().shared()
    }

    async fn exit_of(&self, proxy: ProxyId) -> Result<Exit, ApiError> {
        let daemon = self.daemon().ok_or_else(stopping)?;
        let found = crate::handlers::proxies::check(&daemon, proxy, AskedBy::Accounts).await?;
        Ok(Exit::of(&found))
    }

    /// Whoever asks next asks anew, unless what was `found` is fresh enough. Says nothing about
    /// settings the proxy got meanwhile.
    fn answered(&self, proxy: ProxyId, version: u64, found: Option<&Found>) {
        if let Some(way) = self.ways().get_mut(&proxy)
            && way.version == version
        {
            way.asking = None;
            if let Some(found) = found {
                way.found = Some((Instant::now(), found.clone()));
            }
        }
    }

    /// Whether the proxy still has the settings `found` was found through.
    fn is_current(&self, found: &Found) -> bool {
        self.version(found.proxy) == found.version
    }

    fn forget(&self, proxy: ProxyId) {
        self.ways().remove(&proxy);
    }

    fn way<'a>(&self, ways: &'a mut HashMap<ProxyId, Way>, proxy: ProxyId) -> &'a mut Way {
        ways.entry(proxy)
            .or_insert_with(|| Way::new(0, &self.timing))
    }

    fn ways(&self) -> MutexGuard<'_, HashMap<ProxyId, Way>> {
        // Every holder leaves the map consistent.
        self.ways.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

/// Tells the accounts' actors and the clients what is stored of them now.
pub(crate) async fn announce(daemon: &Daemon, accounts: &[InstanceId]) {
    for id in accounts.iter().copied() {
        let account = match daemon.store.call(move |store| store.instance(id)).await {
            Ok(Some(account)) => account,
            Ok(None) => continue,
            Err(error) => {
                tracing::warn!(instance = %id, code = %error.code, "could not read an account whose time zone is no longer confirmed");
                continue;
            }
        };
        if let Some(handle) = daemon.instances.get(id) {
            handle.config_changed(account.clone(), false);
        }
        let view = instance_view(daemon, account).await;
        daemon
            .events
            .publish(Event::InstanceChanged(Box::new(view)));
    }
}

/// A restore wrote proxies, so nothing found through any of them counts any more. The accounts
/// beside the `restored` ones, which it announces itself, may have lost what was confirmed.
pub(crate) async fn restored(daemon: &Daemon, restored: impl Iterator<Item = InstanceId>) {
    let restored: HashSet<InstanceId> = restored.collect();
    let read = daemon
        .store
        .call(|store| Ok((store.regions()?, store.list_proxies()?)))
        .await;
    let (accounts, proxies) = match read {
        Ok(read) => read,
        Err(error) => {
            tracing::warn!(code = %error.code, "could not read the accounts after a restore");
            return;
        }
    };
    let proxies: Vec<_> = proxies.iter().map(|proxy| proxy.id).collect();
    daemon.regions.way_changed(&proxies);
    let others: Vec<_> = accounts
        .into_iter()
        .map(|(account, _)| account)
        .filter(|account| !account.is_timezone_settled && !restored.contains(&account.id))
        .map(|account| account.id)
        .collect();
    announce(daemon, &others).await;
}

fn stopping() -> ApiError {
    ApiError::internal("the daemon is stopping")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn what_tells_the_exits_apart_is_new_with_the_settings() {
        let regions = Regions::new(RegionTiming::default());
        let proxy = ProxyId::generate();
        let first = regions.exits(proxy, 0);
        assert!(Arc::ptr_eq(&first, &regions.exits(proxy, 0)));

        regions.way_changed([&proxy]);
        let second = regions.exits(proxy, regions.version(proxy));
        assert!(!Arc::ptr_eq(&first, &second));
        // A check that began before the change keeps what it learns to itself.
        let late = regions.exits(proxy, 0);
        assert!(!Arc::ptr_eq(&late, &first) && !Arc::ptr_eq(&late, &second));
    }
}
