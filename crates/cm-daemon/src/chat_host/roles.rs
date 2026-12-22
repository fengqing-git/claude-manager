//! One role of a host (`terminal` or `bridge`): the session that fills it, what it printed,
//! and the one window watching it.

use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

use cm_proto::{ChatHostRoleState, ChatHostRoleStatus, ChatHostWait, TtySize};
use tokio::sync::mpsc;
use tokio_util::sync::CancellationToken;

use super::line_log::LineLog;
use super::outbox::{Item, Outbox};
use super::terminal_log::TerminalLog;
use crate::runtime::SessionInput;
use crate::streams::attach::clipboard::ClipboardGate;

/// The bridge's line log, which only blocking tasks touch; `None` before the session made it
/// and once the host ended.
#[derive(Clone, Default)]
pub(crate) struct BridgeFile(Arc<Mutex<Option<LineLog>>>);

impl BridgeFile {
    pub(crate) fn lock(&self) -> MutexGuard<'_, Option<LineLog>> {
        self.0.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Removes the files, once nothing appends to them any more. Blocking.
    pub(crate) fn remove(&self) {
        if let Some(log) = self.lock().take()
            && let Err(error) = log.remove()
        {
            tracing::warn!(error = %crate::errors::Chain(&error), "could not remove a bridge log");
        }
    }
}

pub(crate) enum RoleLog {
    Terminal(Box<TerminalLog>),
    Bridge {
        file: BridgeFile,
        first: u64,
        /// The line the next one handed to viewers gets.
        next: u64,
    },
    /// The host ended, and with it what was kept.
    Dropped {
        first: u64,
        next: u64,
        size: Option<TtySize>,
    },
}

impl RoleLog {
    fn positions(&self) -> (u64, u64, Option<TtySize>) {
        match self {
            Self::Terminal(log) => (log.first(), log.next(), Some(log.size().into())),
            Self::Bridge { first, next, .. } => (*first, *next, None),
            Self::Dropped { first, next, size } => (*first, *next, *size),
        }
    }

    /// Lets go of what was kept, and gives back the bridge's files to remove.
    pub(crate) fn drop_kept(&mut self) -> Option<BridgeFile> {
        let (first, next, size) = self.positions();
        match std::mem::replace(self, Self::Dropped { first, next, size }) {
            Self::Bridge { file, .. } => Some(file),
            _ => None,
        }
    }
}

/// The window watching a role.
pub(crate) struct Viewer {
    pub(crate) id: u64,
    pub(crate) outbox: Outbox,
    pub(crate) gate: ClipboardGate,
    /// The viewer that started the session, and so is told its progress and `ready`.
    pub(crate) is_starter: bool,
}

/// Reaches a session that is starting or running.
pub(crate) struct Controls {
    pub(crate) input: mpsc::Sender<SessionInput>,
    /// Cancelled to end the program, or to give up starting it.
    pub(crate) stop: CancellationToken,
}

pub(crate) struct Role {
    /// Tells this role's sessions apart, so that one that was replaced changes nothing.
    pub(crate) generation: u64,
    pub(crate) state: ChatHostRoleState,
    /// What it waits for before its program is started.
    pub(crate) waits_for: Option<ChatHostWait>,
    pub(crate) log: RoleLog,
    pub(crate) viewer: Option<Viewer>,
    /// While the session starts or runs.
    pub(crate) controls: Option<Controls>,
    /// Whether the app takes copies from Linux, as its `terminal.attach` said; every later
    /// viewer is the app too.
    pub(crate) clipboard: bool,
    pub(crate) is_tty: bool,
    pub(crate) accepts_images: bool,
}

impl Role {
    pub(crate) fn is_active(&self) -> bool {
        self.controls.is_some()
    }

    pub(crate) fn status(&self) -> ChatHostRoleStatus {
        let (first, next, size) = self.log.positions();
        ChatHostRoleStatus {
            state: self.state.clone(),
            first,
            next,
            size,
            has_viewer: self.viewer.is_some(),
            waits_for: self
                .waits_for
                .filter(|_| self.state == ChatHostRoleState::Starting),
        }
    }

    /// Lets the viewer go with `last`, its final message.
    pub(crate) fn release_viewer(&mut self, last: Item) {
        if let Some(viewer) = self.viewer.take() {
            viewer.outbox.push(last);
        }
    }

    /// Stops the session, if one starts or runs.
    pub(crate) fn stop(&self) {
        if let Some(controls) = &self.controls {
            controls.stop.cancel();
        }
    }
}
