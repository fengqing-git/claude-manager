//! What runs on the servers right now — background jobs, transfers, terminals and forwarded
//! ports — so the app can show it and the daemon can end it when a server or an account's
//! access goes away. Kept only in memory.

use std::collections::HashMap;
use std::sync::atomic::{AtomicU16, AtomicU32, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

use cm_model::{InstanceId, SshServerId};
use cm_proto::SshForward;
use jiff::Timestamp;
use tokio_util::sync::CancellationToken;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Kind {
    Job,
    Transfer,
    Terminal,
    Forward,
}

/// A forwarded port, as `sshServer.activity` lists it.
#[derive(Debug)]
pub(crate) struct ForwardInfo {
    pub(crate) id: String,
    /// 0 until the hub listens.
    pub(crate) guest_port: AtomicU16,
    pub(crate) target: String,
    pub(crate) connections: AtomicU32,
    pub(crate) opened_at: Timestamp,
}

struct Item {
    server: SshServerId,
    /// `None` for the app's own terminals.
    instance: Option<InstanceId>,
    kind: Kind,
    cancel: CancellationToken,
    forward: Option<Arc<ForwardInfo>>,
}

#[derive(Default)]
struct State {
    next: u64,
    items: HashMap<u64, Item>,
    used: HashMap<SshServerId, Timestamp>,
}

#[derive(Default)]
pub(crate) struct Work {
    state: Arc<Mutex<State>>,
}

/// Keeps one piece of work listed until dropped. Its token is cancelled when the work must
/// end.
pub(crate) struct Registered {
    state: Arc<Mutex<State>>,
    key: u64,
    cancel: CancellationToken,
}

impl Registered {
    pub(crate) fn cancelled(&self) -> &CancellationToken {
        &self.cancel
    }
}

impl Drop for Registered {
    fn drop(&mut self) {
        lock(&self.state).items.remove(&self.key);
    }
}

impl Work {
    pub(crate) fn register(
        &self,
        server: SshServerId,
        instance: Option<InstanceId>,
        kind: Kind,
        forward: Option<Arc<ForwardInfo>>,
    ) -> Registered {
        let cancel = CancellationToken::new();
        let mut state = lock(&self.state);
        state.next += 1;
        let key = state.next;
        state.items.insert(
            key,
            Item {
                server,
                instance,
                kind,
                cancel: cancel.clone(),
                forward,
            },
        );
        state.used.insert(server, Timestamp::now());
        drop(state);
        Registered {
            state: Arc::clone(&self.state),
            key,
            cancel,
        }
    }

    pub(crate) fn touch(&self, server: SshServerId) {
        lock(&self.state).used.insert(server, Timestamp::now());
    }

    /// Ends the work on `server` of `instance`, or of everyone (the app's terminals too) when
    /// `None`.
    pub(crate) fn end(&self, server: SshServerId, instance: Option<InstanceId>) -> usize {
        self.end_where(|item| {
            item.server == server && (instance.is_none() || item.instance == instance)
        })
    }

    /// Ends everything an account's Claude started, on every server.
    pub(crate) fn end_account(&self, instance: InstanceId) -> usize {
        self.end_where(|item| item.instance == Some(instance))
    }

    pub(crate) fn end_all(&self) -> usize {
        self.end_where(|_| true)
    }

    fn end_where(&self, matches: impl Fn(&Item) -> bool) -> usize {
        let state = lock(&self.state);
        let mut ended = 0;
        for item in state.items.values().filter(|item| matches(item)) {
            item.cancel.cancel();
            ended += 1;
        }
        ended
    }

    /// Closes one forwarded port; `false` when there is none with this id.
    pub(crate) fn close_forward(&self, id: &str) -> bool {
        let state = lock(&self.state);
        let found = state.items.values().find(|item| {
            item.forward
                .as_ref()
                .is_some_and(|forward| forward.id == id)
        });
        match found {
            Some(item) => {
                item.cancel.cancel();
                true
            }
            None => false,
        }
    }

    pub(crate) fn count(&self, server: SshServerId, kind: Kind) -> u32 {
        let state = lock(&self.state);
        let count = state
            .items
            .values()
            .filter(|item| {
                item.server == server && item.kind == kind && !item.cancel.is_cancelled()
            })
            .count();
        u32::try_from(count).unwrap_or(u32::MAX)
    }

    /// The open forwards on `server`, or of `instance` on any server.
    pub(crate) fn forwards(
        &self,
        server: Option<SshServerId>,
        instance: Option<InstanceId>,
    ) -> Vec<SshForward> {
        let state = lock(&self.state);
        let mut forwards: Vec<SshForward> = state
            .items
            .values()
            .filter(|item| server.is_none_or(|server| item.server == server))
            .filter(|item| instance.is_none() || item.instance == instance)
            .filter(|item| !item.cancel.is_cancelled())
            .filter_map(|item| {
                let forward = item.forward.as_ref()?;
                Some(SshForward {
                    id: forward.id.clone(),
                    server: item.server,
                    instance: item.instance?,
                    guest_port: forward.guest_port.load(Ordering::Relaxed),
                    target: forward.target.clone(),
                    connections: forward.connections.load(Ordering::Relaxed),
                    opened_at: forward.opened_at,
                })
            })
            .collect();
        forwards.sort_by_key(|forward| forward.opened_at);
        forwards
    }

    pub(crate) fn last_used(&self, server: SshServerId) -> Option<Timestamp> {
        lock(&self.state).used.get(&server).copied()
    }

    pub(crate) fn forget(&self, server: SshServerId) {
        lock(&self.state).used.remove(&server);
    }
}

fn lock(state: &Mutex<State>) -> MutexGuard<'_, State> {
    state.lock().unwrap_or_else(PoisonError::into_inner)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn forward(id: &str) -> Arc<ForwardInfo> {
        Arc::new(ForwardInfo {
            id: id.to_owned(),
            guest_port: AtomicU16::new(5432),
            target: "127.0.0.1:5432".to_owned(),
            connections: AtomicU32::new(2),
            opened_at: Timestamp::now(),
        })
    }

    #[test]
    fn work_is_listed_until_dropped_and_ended_by_server_or_account() {
        let work = Work::default();
        let (server, other) = (SshServerId::generate(), SshServerId::generate());
        let (first, second) = (InstanceId::generate(), InstanceId::generate());
        let job = work.register(server, Some(first), Kind::Job, None);
        let theirs = work.register(server, Some(second), Kind::Job, None);
        let terminal = work.register(server, None, Kind::Terminal, None);
        let elsewhere = work.register(other, Some(first), Kind::Transfer, None);
        assert_eq!(work.count(server, Kind::Job), 2);
        assert_eq!(work.end(server, Some(first)), 1);
        assert!(job.cancelled().is_cancelled());
        assert!(!theirs.cancelled().is_cancelled() && !terminal.cancelled().is_cancelled());
        assert_eq!(
            work.count(server, Kind::Job),
            1,
            "an ended job no longer counts"
        );
        work.end_account(first);
        assert!(elsewhere.cancelled().is_cancelled());
        assert!(!theirs.cancelled().is_cancelled());
        work.end(server, None);
        assert!(theirs.cancelled().is_cancelled() && terminal.cancelled().is_cancelled());
        drop((job, theirs, terminal, elsewhere));
        assert_eq!(work.count(server, Kind::Job), 0);
        assert!(work.last_used(server).is_some());
    }

    #[test]
    fn forwards_are_listed_and_closed_by_id() {
        let work = Work::default();
        let (server, instance) = (SshServerId::generate(), InstanceId::generate());
        let open = work.register(
            server,
            Some(instance),
            Kind::Forward,
            Some(forward("ssh-forward:1")),
        );
        let listed = work.forwards(Some(server), None);
        assert_eq!(listed.len(), 1);
        assert_eq!(listed[0].connections, 2);
        assert_eq!(listed[0].instance, instance);
        assert!(work.forwards(None, Some(InstanceId::generate())).is_empty());
        assert!(!work.close_forward("ssh-forward:2"));
        assert!(work.close_forward("ssh-forward:1"));
        assert!(open.cancelled().is_cancelled());
        assert!(work.forwards(Some(server), None).is_empty());
    }
}
