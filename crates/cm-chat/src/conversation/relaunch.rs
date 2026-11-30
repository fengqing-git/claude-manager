//! Full access comes only with a launch: going into it or out of it ends this `claude` and starts
//! it again on the same conversation in the new mode (`stage2.md`, `Relaunch`). The log goes on:
//! the old `claude`'s exit is the relaunch's, not the conversation's end, and the new one's
//! `hello` makes it active again in the mode asked for. What waits is sent then.

use cm_chat_proto::{CardState, ChatEndReason, PermissionModeId};

use super::timers::Purpose;
use super::{Conversation, Phase, Request};

/// The new `claude` has this long to say `hello`, as the bridge has to say `ready`.
const RELAUNCH_WAIT_MS: u64 = 180_000;
/// After the new `hello`, the old `claude`'s exit is waited for this long, then no longer.
const EXIT_WAIT_MS: u64 = 10_000;

#[derive(Debug, Clone)]
pub(super) struct Relaunching {
    mode: PermissionModeId,
    /// The old `claude`'s exit came.
    has_exited: bool,
    /// The new one said `hello`.
    has_hello: bool,
}

impl Conversation {
    pub(super) fn begin_relaunch(&mut self, mode: PermissionModeId) {
        self.controls.end_switches();
        for purpose in [
            Purpose::ModePress,
            Purpose::ModelAnswer,
            Purpose::EffortAnswer,
            Purpose::PlanDeadline,
            Purpose::PlanFooter,
            Purpose::ModelRead,
        ] {
            self.timers.cancel(purpose);
        }
        self.plan_follow = None;
        self.model_read.finish();
        self.end_desktop_switches();
        self.set_attention(None);
        self.is_dialog_waiting = false;
        self.forget_menu();
        self.controls.observed_mode = None;
        self.controls.dialog = None;
        self.relaunch = Some(Relaunching {
            mode,
            has_exited: false,
            has_hello: false,
        });
        self.phase = Phase::Waiting;
        self.start_timer(Purpose::Relaunch, RELAUNCH_WAIT_MS);
        self.request(Request::Relaunch { mode });
    }

    /// Whether this exit was the old `claude`'s, which the relaunch ended.
    pub(super) fn relaunch_exited(&mut self) -> bool {
        let Some(relaunch) = &mut self.relaunch else {
            return false;
        };
        if relaunch.has_exited {
            return false;
        }
        relaunch.has_exited = true;
        if relaunch.has_hello {
            self.relaunch = None;
            self.timers.cancel(Purpose::Relaunch);
        }
        true
    }

    /// The new `claude`'s `hello`: the conversation goes on in the mode asked for.
    pub(super) fn relaunched(&mut self, model: Option<String>) {
        let Some(relaunch) = &mut self.relaunch else {
            return;
        };
        if relaunch.has_hello {
            return;
        }
        relaunch.has_hello = true;
        let mode = relaunch.mode;
        if relaunch.has_exited {
            self.relaunch = None;
            self.timers.cancel(Purpose::Relaunch);
        } else {
            self.start_timer(Purpose::Relaunch, EXIT_WAIT_MS);
        }
        self.launched_mode = mode;
        self.controls.set_mode(mode);
        if model.is_some() {
            self.controls.model = model;
        }
        self.phase = Phase::Active;
    }

    pub(super) fn relaunch_timed_out(&mut self) {
        let Some(relaunch) = self.relaunch.take() else {
            return;
        };
        // Its exit never came to the conversation, which goes on.
        if relaunch.has_hello {
            return;
        }
        self.fall_back(ChatEndReason::Failed, CardState::Cancelled);
        self.request(Request::CloseBridge);
    }
}
