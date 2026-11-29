//! The loop's side of receiver plugins: which account's Linux should have which plugins, and
//! when to bring it in line. Only running seats get plugins, from a list fetched during this
//! sign-in; an account that stopped being a seat loses the ones it got. Without such a list
//! nothing changes, and a list that skipped a document removes nothing. The worker does the
//! work one account at a time and reports back here.

use std::collections::{BTreeSet, HashMap, HashSet};
use std::sync::Arc;

use cm_model::InstanceId;
use cm_proto::{InstanceState, InstanceStatus, ReceiverPluginStatus, SetupState};
use jiff::Timestamp;
use tokio::sync::mpsc;
use tokio::task::JoinHandle;
use tokio_util::sync::CancellationToken;
use uuid::Uuid;

use super::Monitor;
use crate::monitoring::plugins::{
    self, Cache, HolderFile, Job, News, NewsKind, Plugin, Server, Work,
};
use crate::runtime::Account;

pub(super) struct PluginLoop {
    work: mpsc::UnboundedSender<Work<Account>>,
    /// The worker's ends until it starts.
    worker: Option<(
        mpsc::UnboundedReceiver<Work<Account>>,
        mpsc::UnboundedSender<News>,
    )>,
    file: HolderFile,
    /// Accounts whose Linux may hold plugins installed from here.
    holders: BTreeSet<InstanceId>,
    is_dirty: bool,
    saving: Option<JoinHandle<()>>,
    /// The adjustment under way (or waiting) for each account.
    jobs: HashMap<InstanceId, Running>,
    /// What each account's status shows.
    shown: HashMap<InstanceId, Vec<ReceiverPluginStatus>>,
    /// The start of Linux and whether it was a seat when last adjusted.
    adjusted: HashMap<InstanceId, (Timestamp, bool)>,
    /// Bumped with every list.
    epoch: u64,
    generation: u64,
    /// The packages the last prune kept.
    pruned: Option<HashSet<String>>,
    /// The last list skipped a document, so it removes nothing.
    is_holding: bool,
}

struct Running {
    generation: u64,
    epoch: u64,
    /// The plugins it installs, by id and package.
    desired: Vec<(Uuid, String)>,
    stop: CancellationToken,
    /// Adjust again once it is done: what the account should have changed meanwhile.
    is_stale: bool,
}

impl PluginLoop {
    pub(super) fn new(data: &std::path::Path) -> (Self, mpsc::UnboundedReceiver<News>) {
        let (work, work_receiver) = mpsc::unbounded_channel();
        let (news, news_receiver) = mpsc::unbounded_channel();
        let plugins = Self {
            work,
            worker: Some((work_receiver, news)),
            file: HolderFile::new(data),
            holders: BTreeSet::new(),
            is_dirty: false,
            saving: None,
            jobs: HashMap::new(),
            shown: HashMap::new(),
            adjusted: HashMap::new(),
            epoch: 0,
            generation: 0,
            pruned: None,
            is_holding: false,
        };
        (plugins, news_receiver)
    }
}

impl Monitor {
    /// Starts the worker and reads which accounts hold plugins.
    pub(super) async fn start_plugins(&mut self) {
        if let Some((work, news)) = self.plugins.worker.take() {
            let cache = Cache::new(self.daemon.paths.data_dir(), Server(Arc::clone(&self.auth)));
            tokio::spawn(plugins::run(work, cache, news));
        }
        let file = self.plugins.file.clone();
        self.plugins.holders = tokio::task::spawn_blocking(move || file.load())
            .await
            .unwrap_or_default();
    }

    /// A list arrived, before the accounts are looked at again: packages it no longer names go,
    /// unless it skipped a document.
    pub(super) fn plugins_listed(&mut self) {
        self.plugins.epoch += 1;
        let Some(mailboxes) = self.mailboxes.as_ref() else {
            return;
        };
        let is_holding = !mailboxes.may_remove();
        if is_holding != self.plugins.is_holding {
            self.plugins.is_holding = is_holding;
            if is_holding {
                tracing::warn!(
                    "a receiver plugin document did not verify; no plugin is removed until a list's documents all do"
                );
            } else {
                tracing::info!("the list's receiver plugin documents all verify again");
            }
        }
        if is_holding {
            return;
        }
        let keep = mailboxes.packages();
        if self.plugins.pruned.as_ref() != Some(&keep) {
            self.plugins.pruned = Some(keep.clone());
            let _ = self.plugins.work.send(Work::Prune(keep));
        }
    }

    /// After a list: every running account whose plugins may differ from it is adjusted.
    pub(super) fn adjust_all_plugins(&mut self) {
        let ids: Vec<InstanceId> = self.accounts.keys().copied().collect();
        for id in ids {
            self.adjust_plugins(id);
        }
    }

    /// Follows the account's Linux: adjusted once it is up and set up, and when it becomes or
    /// stops being a seat; nothing is shown while it is down.
    pub(super) fn plugins_follow(&mut self, id: InstanceId, status: &InstanceStatus) {
        if status.state != InstanceState::Running {
            self.plugins.adjusted.remove(&id);
            if let Some(job) = self.plugins.jobs.get_mut(&id) {
                job.stop.cancel();
            }
            self.show_plugins(id, Vec::new());
            return;
        }
        if !is_ready(status) {
            return;
        }
        let now = (status.since, self.saved.accounts.contains_key(&id));
        if self.plugins.adjusted.get(&id) == Some(&now) {
            return;
        }
        self.plugins.adjusted.insert(id, now);
        if let Some(job) = self.plugins.jobs.get_mut(&id) {
            job.stop.cancel();
            job.is_stale = true;
            return;
        }
        self.adjust_plugins(id);
    }

    /// Brings the account's plugins in line with the list, if it is a running seat or holds
    /// plugins from when it was one.
    fn adjust_plugins(&mut self, id: InstanceId) {
        let Some(mailboxes) = self.mailboxes.as_ref().filter(|_| self.is_signed_in) else {
            return;
        };
        let Some(handle) = self.daemon.instances.get(id) else {
            return;
        };
        if !handle.with_status(is_ready) {
            return;
        }
        let desired = match self.saved.accounts.get(&id) {
            Some(seat) => mailboxes.plugins_for(&seat.email),
            None => Vec::new(),
        };
        if desired.is_empty() && !self.plugins.holders.contains(&id) {
            self.show_plugins(id, Vec::new());
            return;
        }
        if let Some(job) = self.plugins.jobs.get_mut(&id) {
            if job.epoch != self.plugins.epoch {
                job.is_stale = true;
                // What it would still install is no longer what the seat should have.
                if job.desired != signature(&desired) {
                    job.stop.cancel();
                }
            }
            return;
        }
        let Some(account) = handle.account().cloned() else {
            return;
        };
        if !desired.is_empty() && self.plugins.holders.insert(id) {
            self.plugins.is_dirty = true;
        }
        self.plugins.generation += 1;
        let stop = CancellationToken::new();
        let running = signature(&desired);
        let job = Job {
            instance: id,
            generation: self.plugins.generation,
            host: account,
            desired,
            may_remove: mailboxes.may_remove(),
            stop: stop.clone(),
        };
        if self.plugins.work.send(Work::Adjust(job)).is_ok() {
            self.plugins.jobs.insert(
                id,
                Running {
                    generation: self.plugins.generation,
                    epoch: self.plugins.epoch,
                    desired: running,
                    stop,
                    is_stale: false,
                },
            );
        }
    }

    pub(super) fn plugins_news(&mut self, news: News) {
        let id = news.instance;
        let Some(job) = self
            .plugins
            .jobs
            .get(&id)
            .filter(|job| job.generation == news.generation)
        else {
            return;
        };
        match news.kind {
            NewsKind::Rows(rows) => {
                if !job.stop.is_cancelled() && self.is_running(id) {
                    self.show_plugins(id, rows);
                }
            }
            NewsKind::Finished { may_hold } => {
                let is_stale = job.is_stale;
                self.plugins.jobs.remove(&id);
                match may_hold {
                    Some(true) => self.plugins.is_dirty |= self.plugins.holders.insert(id),
                    Some(false) => self.plugins.is_dirty |= self.plugins.holders.remove(&id),
                    None => {}
                }
                if is_stale {
                    self.adjust_plugins(id);
                }
            }
        }
    }

    /// Nothing is adjusted without a sign-in; what is under way stops after its current step.
    pub(super) fn plugins_signed_out(&mut self) {
        for job in self.plugins.jobs.values() {
            job.stop.cancel();
        }
        let shown: Vec<InstanceId> = self.plugins.shown.keys().copied().collect();
        for id in shown {
            self.show_plugins(id, Vec::new());
        }
        self.plugins.adjusted.clear();
    }

    pub(super) fn plugins_forget(&mut self, id: InstanceId) {
        if let Some(job) = self.plugins.jobs.remove(&id) {
            job.stop.cancel();
        }
        self.plugins.shown.remove(&id);
        self.plugins.adjusted.remove(&id);
        self.plugins.is_dirty |= self.plugins.holders.remove(&id);
    }

    fn show_plugins(&mut self, id: InstanceId, rows: Vec<ReceiverPluginStatus>) {
        let previous = self.plugins.shown.get(&id).map_or(&[][..], Vec::as_slice);
        if previous == rows.as_slice() {
            return;
        }
        if let Some(handle) = self.daemon.instances.get(id) {
            handle.set_receiver_plugins(rows.clone());
        }
        if rows.is_empty() {
            self.plugins.shown.remove(&id);
        } else {
            self.plugins.shown.insert(id, rows);
        }
    }

    /// Writes which accounts hold plugins when that changed, one write at a time.
    pub(super) fn save_plugin_holders_soon(&mut self) {
        let plugins = &mut self.plugins;
        if !plugins.is_dirty
            || plugins
                .saving
                .as_ref()
                .is_some_and(|saving| !saving.is_finished())
        {
            return;
        }
        plugins.is_dirty = false;
        let (file, holders) = (plugins.file.clone(), plugins.holders.clone());
        plugins.saving = Some(tokio::task::spawn_blocking(move || {
            if let Err(error) = file.save(&holders) {
                tracing::warn!(%error, "could not save which accounts hold receiver plugins");
            }
        }));
    }

    pub(super) async fn save_plugin_holders_now(&mut self) {
        if let Some(saving) = self.plugins.saving.take() {
            let _ = saving.await;
        }
        self.save_plugin_holders_soon();
        if let Some(saving) = self.plugins.saving.take() {
            let _ = saving.await;
        }
    }
}

fn signature(plugins: &[Plugin]) -> Vec<(Uuid, String)> {
    plugins
        .iter()
        .map(|plugin| (plugin.id, plugin.sha256.clone()))
        .collect()
}

/// Linux runs and its own first-time setup is over: install scripts that use apt would
/// otherwise find it busy.
fn is_ready(status: &InstanceStatus) -> bool {
    status.state == InstanceState::Running
        && !matches!(
            status.setup,
            Some(SetupState::Pending | SetupState::Running { .. })
        )
}
