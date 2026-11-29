//! The one window watching each role: `chatHost.attach` takes over from the one before, which
//! is told `taken_over`; one that falls too far behind is told `lagged`. Either way the program
//! goes on.

use cm_proto::{ApiError, ChatHostDetachReason, ChatHostRole, ChatHostRoleState, ErrorCode};
use jiff::Timestamp;
use tokio::sync::mpsc;
use tokio_util::sync::CancellationToken;

use super::host::Host;
use super::lifecycle::gone;
use super::outbox::{Item, Outbox};
use super::roles::{RoleLog, Viewer};
use super::watch::{Replaying, Watching};
use crate::streams::attach::clipboard::ClipboardGate;

impl Host {
    /// Watches `role` again from a replay of what it kept after `after`.
    pub(crate) fn watch(
        &self,
        role: ChatHostRole,
        after: Option<u64>,
        viewer_id: u64,
    ) -> Result<Watching, ApiError> {
        let mut state = self.lock();
        if !state.is_live() {
            return Err(gone(&self.id));
        }
        if state.is_daemons() && role == ChatHostRole::Bridge {
            return Err(ApiError::invalid_request(
                "the daemon runs this chat: only its terminal is watched",
            ));
        }
        let Some(filled) = state.slot(role).as_mut() else {
            return Err(ApiError::new(
                ErrorCode::NotFound,
                "the chat host's role has no session",
            ));
        };
        filled.release_viewer(Item::Detached(ChatHostDetachReason::TakenOver));
        let (outbox, items) = Outbox::new();
        let replay = match &filled.log {
            RoleLog::Terminal(log) => Replaying::Terminal(log.replay(after)),
            RoleLog::Bridge { file, first, next } => Replaying::Bridge {
                file: file.clone(),
                after,
                first: *first,
                until: *next,
            },
            RoleLog::Dropped { .. } => return Err(gone(&self.id)),
        };
        let gate = ClipboardGate::new(filled.clipboard, self.preferences.clone());
        let typed = gate.input();
        let (input, stop) = match &filled.controls {
            Some(controls) => (controls.input.clone(), controls.stop.clone()),
            // The program ended: the replay is followed by how.
            None => (mpsc::channel(1).0, CancellationToken::new()),
        };
        match &filled.state {
            ChatHostRoleState::Exited { status } => {
                let status = status.unwrap_or(cm_proto::ExitStatus::Code(0));
                outbox.push(Item::Exit(status));
            }
            ChatHostRoleState::Failed { error } => {
                outbox.push(Item::Error(error.clone()));
            }
            ChatHostRoleState::Starting | ChatHostRoleState::Running => {
                filled.viewer = Some(Viewer {
                    id: viewer_id,
                    outbox: outbox.clone(),
                    gate,
                    is_starter: false,
                });
            }
        }
        let watching = Watching {
            role,
            viewer_id,
            items,
            outbox,
            input,
            typed,
            stop,
            is_tty: filled.is_tty,
            accepts_images: filled.accepts_images,
            replay: Some(replay),
        };
        state.terminal_exited_at = None;
        state.touched_at = Timestamp::now();
        state.refresh_idle();
        self.publish(&state);
        Ok(watching)
    }

    /// The viewer went: it detached, its connection closed, or it was let go.
    pub(crate) fn viewer_left(&self, role: ChatHostRole, viewer_id: u64) {
        let mut state = self.lock();
        let Some(filled) = state.slot(role).as_mut() else {
            return;
        };
        if filled
            .viewer
            .as_ref()
            .is_none_or(|viewer| viewer.id != viewer_id)
        {
            return;
        }
        if let Some(viewer) = filled.viewer.take() {
            viewer.outbox.queued().close();
        }
        state.refresh_idle();
        self.publish(&state);
    }

    /// The viewer fell too far behind: it is let go, to attach again with `after`.
    pub(crate) fn lag(&self, role: ChatHostRole, generation: u64, viewer_id: u64) {
        let mut state = self.lock();
        let Some(filled) = state.session(role, generation) else {
            return;
        };
        if filled
            .viewer
            .as_ref()
            .is_none_or(|viewer| viewer.id != viewer_id)
        {
            return;
        }
        tracing::debug!(host = %self.id, ?role, "a viewer fell behind");
        filled.release_viewer(Item::Detached(ChatHostDetachReason::Lagged));
        state.refresh_idle();
        self.publish(&state);
    }
}
