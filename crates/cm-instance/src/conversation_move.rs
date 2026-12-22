//! How far the conversations that are not in the mounted view yet are on their way into it:
//! those on Linux's own disk, and those in the account's own project folders that the library's
//! take the place of.
//!
//! Linux moves its own beside the mounted view and holds a lock meanwhile (`cm_guest::mounts`).
//! From each mount on, one follower waits for that lock and then reads what the move reports, so
//! whoever wants to know asks Linux nothing. It brings the others over next
//! (`own_conversations`), and does so again whenever a shared folder came back while the view
//! stayed mounted.

use std::sync::Arc;
use std::time::Duration;

use bytes::Bytes;
use cm_guest::mounts::{CONVERSATIONS_MIGRATION_REPORT, CONVERSATIONS_MOVE_LOCK};
use cm_guest::{ExitStatus, RunOpts};
use tokio::time::Instant;

use crate::conversation_status::{
    ConversationMount, ConversationMove, MAX_REPORT_BYTES, MoveSummary,
};
use crate::error::{InstanceError, chain};
use crate::machine::Machine;
use crate::own_conversations;
use crate::runtime::Inner;
use crate::state::InstanceEvent;

/// How long one command in Linux waits for the move, in seconds; another follows while it
/// goes on.
const WAIT_SECS: u64 = 600;
/// That, and what the command itself may take.
const COMMAND_LIMIT: Duration = Duration::from_secs(WAIT_SECS + 30);
/// What the command ends with when the move still goes on.
const STILL_MOVING: u32 = 75;
/// How often in a row Linux may fail to answer (the connection dropped, say).
const TRIES: u32 = 5;
const RETRY_PAUSE: Duration = Duration::from_secs(2);

/// The conversation view, and how moving conversations into it goes.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct View {
    pub mount: ConversationMount,
    /// `None` unless the view is mounted.
    pub progress: Option<ConversationMove>,
    /// How often it was mounted.
    pub mounts: u64,
    /// How often a move into it began, so that the follower of an earlier one settles nothing.
    moves: u64,
}

impl View {
    pub(crate) fn new() -> Self {
        Self {
            mount: ConversationMount::Pending,
            progress: None,
            mounts: 0,
            moves: 0,
        }
    }

    /// Takes over what an update of the shared folders did; whether the view was mounted or
    /// went away by it. A view that stays mounted keeps its move.
    fn update(&mut self, mount: ConversationMount) -> bool {
        let was_mounted = self.progress.is_some();
        let is_mounted = matches!(mount, ConversationMount::Mounted(_));
        self.mount = mount;
        if is_mounted != was_mounted {
            self.mounts += u64::from(is_mounted);
            self.progress = is_mounted.then_some(ConversationMove::Moving);
            self.moves += u64::from(is_mounted);
        }
        is_mounted != was_mounted
    }

    /// Begins another move while the view stays mounted; `None` when it is not.
    fn begin(&mut self) -> Option<u64> {
        self.progress.as_mut().map(|progress| {
            *progress = ConversationMove::Moving;
            self.moves += 1;
            self.moves
        })
    }

    /// Whether the `number`-th move goes on.
    fn is_moving(&self, number: u64) -> bool {
        self.moves == number && self.progress == Some(ConversationMove::Moving)
    }

    /// Ends the `number`-th move; whether it still went on.
    fn settle(&mut self, number: u64, outcome: ConversationMove) -> bool {
        let is_moving = self.is_moving(number);
        if is_moving {
            self.progress = Some(outcome);
        }
        is_moving
    }
}

/// Conversations are about to come into the view: says so if it is mounted, until they have. A
/// view that is not mounted yet says so by itself once it is.
pub(crate) fn begin(inner: &Arc<Inner>, machine: &Arc<Machine>) {
    let mut number = None;
    machine.view.send_if_modified(|view| {
        number = view.begin();
        number.is_some()
    });
    if let Some(number) = number {
        follow(inner, machine, number, false);
        inner.emit(InstanceEvent::ConversationsChanged);
    }
}

/// Takes over what an update of the shared folders did with the view, and follows the move
/// into one that was mounted by it.
pub(crate) fn record(inner: &Arc<Inner>, machine: &Arc<Machine>, mount: ConversationMount) {
    let problem = match &mount {
        ConversationMount::Failed(problem) => Some(problem.detail.clone()),
        _ => None,
    };
    let mut has_switched = false;
    let mut new_move = None;
    let is_new = machine.view.send_if_modified(|view| {
        if view.mount == mount {
            return false;
        }
        has_switched = view.update(mount);
        if has_switched && view.progress.is_some() {
            new_move = Some(view.moves);
        }
        true
    });
    if let Some(detail) = problem.filter(|_| is_new) {
        tracing::warn!(instance = %inner.spec.id, %detail, "the conversation view is not mounted");
    }
    if let Some(number) = new_move {
        follow(inner, machine, number, true);
    }
    if has_switched {
        inner.emit(InstanceEvent::ConversationsChanged);
    }
}

/// Sees the `number`-th move to its end: Linux's own, then the rest. `is_first`: it began with
/// the mount.
fn follow(inner: &Arc<Inner>, machine: &Arc<Machine>, number: u64, is_first: bool) {
    let inner = Arc::clone(inner);
    let machine = Arc::clone(machine);
    tokio::spawn(async move {
        let mut view = machine.view.subscribe();
        // The view went away, or another move began; each is followed anew.
        let is_over = async {
            let _ = view.wait_for(|view| !view.is_moving(number)).await;
        };
        let work = async {
            // The update of the shared folders it began with has ended.
            drop(inner.shares_lock.lock().await);
            let switched = Instant::now();
            let summary = report(&machine).await;
            if is_first {
                log(&inner, summary.as_ref());
            }
            let of_linux = summary.map_or(ConversationMove::Unknown, |summary| summary.outcome());
            match own_conversations::after_switch(&inner, &machine, switched).await {
                ConversationMove::Done => of_linux,
                outcome => outcome,
            }
        };
        let outcome = tokio::select! {
            () = machine.tasks.cancelled() => return,
            () = is_over => return,
            outcome = work => outcome,
        };
        let is_settled = machine
            .view
            .send_if_modified(|view| view.settle(number, outcome));
        if is_settled {
            inner.emit(InstanceEvent::ConversationsChanged);
        }
    });
}

/// What Linux reports once the move has ended; `None` when it does not say.
async fn report(machine: &Machine) -> Option<MoveSummary> {
    let script = script(&machine.user.home);
    let mut failures = 0;
    loop {
        let error = match ask(machine, &script).await {
            Ok(output) => match output.status {
                ExitStatus::Code(0) => return MoveSummary::parse(&output.stdout),
                ExitStatus::Code(STILL_MOVING) => {
                    failures = 0;
                    continue;
                }
                ExitStatus::Lost => "the connection dropped".to_owned(),
                // There is no report.
                _ => return None,
            },
            Err(error) => chain(&error),
        };
        failures += 1;
        tracing::debug!(%error, failures, "cannot wait for the end of the conversations' move");
        if failures == TRIES {
            return None;
        }
        tokio::time::sleep(RETRY_PAUSE).await;
    }
}

async fn ask(machine: &Machine, script: &str) -> Result<cm_guest::Output, InstanceError> {
    let options = RunOpts {
        timeout: COMMAND_LIMIT,
        max_output: MAX_REPORT_BYTES,
        ..RunOpts::default()
    };
    let client = machine.connected_client().await?;
    let output = client
        .run_with_input_ended_on_drop(script, Bytes::new(), options)
        .await?;
    Ok(output)
}

/// Waits for the lock the move holds, then prints its report. The marker line names it in a log
/// of guest commands.
fn script(home: &str) -> String {
    let lock = cm_guest::quote(CONVERSATIONS_MOVE_LOCK);
    let report = cm_guest::quote(&format!("{home}/{CONVERSATIONS_MIGRATION_REPORT}"));
    format!(
        "# cm-conversations: moved\n\
         flock -s -w {WAIT_SECS} -E {STILL_MOVING} {lock} true\n\
         [ $? -ne {STILL_MOVING} ] || exit {STILL_MOVING}\n\
         head -c {MAX_REPORT_BYTES} -- {report}\n"
    )
}

/// Says once how a move ended, by numbers alone: the names in the report are the person's.
fn log(inner: &Inner, summary: Option<&MoveSummary>) {
    let instance = inner.spec.id;
    let Some(summary) = summary else {
        tracing::warn!(
            %instance,
            "Linux did not say whether its own conversations are in the view"
        );
        return;
    };
    let MoveSummary {
        copied,
        joined,
        present,
        diverged,
        failed,
        waiting,
        ..
    } = summary;
    if summary.outcome() == ConversationMove::Done && *failed == 0 && *diverged == 0 {
        tracing::info!(
            %instance,
            copied,
            joined,
            present,
            "the conversations on Linux's own disk are in the view"
        );
    } else {
        tracing::warn!(
            %instance,
            copied,
            joined,
            present,
            diverged,
            failed,
            waiting,
            error = summary.error.as_deref(),
            "some conversations stay on Linux's own disk: what failed or waits is tried again at \
             the next mount; of what diverged the view holds a different version"
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::conversation_status::{ConversationLayout, MountProblem, MountProblemKind};

    fn mounted(library: &str) -> ConversationMount {
        ConversationMount::Mounted(ConversationLayout {
            library: library.into(),
            private: "/own".into(),
            rules: cm_conversations::Rules::default(),
        })
    }

    #[test]
    fn a_move_begins_with_each_mount_and_ends_with_the_view() {
        let mut view = View::new();
        assert_eq!((view.progress, view.mounts), (None, 0));
        assert!(view.update(mounted("/library")));
        assert!(view.is_moving(1));

        // Still mounted, by whatever rules: the move goes on, or stays as it ended.
        assert!(!view.update(mounted("/elsewhere")));
        assert!(view.is_moving(1));
        assert!(view.settle(1, ConversationMove::Unfinished));
        assert!(!view.update(mounted("/library")));
        assert_eq!(view.progress, Some(ConversationMove::Unfinished));
        assert!(!view.settle(1, ConversationMove::Done), "it has ended");

        let problem = MountProblem {
            kind: MountProblemKind::NotMounted,
            detail: "the connection dropped".into(),
        };
        assert!(view.update(ConversationMount::Failed(problem)));
        assert_eq!(view.progress, None);
        assert!(!view.update(ConversationMount::Off));
        assert_eq!((view.progress, view.mounts), (None, 1));
    }

    #[test]
    fn an_earlier_mount_settles_nothing_of_a_later_one() {
        let mut view = View::new();
        view.update(mounted("/library"));
        view.update(ConversationMount::Off);
        assert!(!view.settle(1, ConversationMove::Done), "not mounted");
        view.update(mounted("/library"));
        assert!(!view.settle(1, ConversationMove::Done));
        assert!(view.is_moving(2));
        assert!(view.settle(2, ConversationMove::Done));
        assert_eq!(view.progress, Some(ConversationMove::Done));
    }

    #[test]
    fn another_move_begins_while_the_view_stays_mounted() {
        let mut view = View::new();
        assert_eq!(view.begin(), None, "not mounted");
        view.update(mounted("/library"));
        assert!(view.settle(1, ConversationMove::Done));
        assert_eq!(view.begin(), Some(2));
        assert!(!view.settle(1, ConversationMove::Done));
        // The shared folders it began with are applied meanwhile.
        assert!(!view.update(mounted("/elsewhere")));
        assert!(view.is_moving(2));
        assert_eq!((view.begin(), view.mounts), (Some(3), 1));
        assert!(!view.is_moving(2));
        assert!(view.settle(3, ConversationMove::Unfinished));
        assert_eq!(view.progress, Some(ConversationMove::Unfinished));
    }

    #[test]
    fn the_report_is_read_once_the_lock_is_free() {
        assert_eq!(
            script("/home/o'neil"),
            "# cm-conversations: moved\n\
             flock -s -w 600 -E 75 '/run/cm-conversations/moving' true\n\
             [ $? -ne 75 ] || exit 75\n\
             head -c 65536 -- '/home/o'\\''neil/.claude/.cm-conversations-migration.json'\n"
        );
    }
}
