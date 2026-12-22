//! What an update of the shared folders could not mount reaches Linux once that works, without
//! a restart: while Linux runs, a project's folder that failed its check (a disk that mounts
//! after Linux started, a network volume that dropped and came back) and the folders of the
//! conversations are looked at again, and a conversation view that Linux did not mount is tried
//! again. Each goes by itself, so one that does not answer holds up none of the others. What
//! stays missing costs one look each time and nothing else.

use std::sync::Arc;
use std::time::Duration;

use tokio::time::{Interval, MissedTickBehavior};

use crate::conversation_status::{ConversationMount, MountProblem, MountProblemKind};
use crate::folder_checks;
use crate::machine::Machine;
use crate::own_conversations;
use crate::prepare;
use crate::runtime::Inner;
use crate::shares;

/// How often missing folders are looked at again, and the first pause before a view that Linux
/// did not mount is tried again.
const RECHECK: Duration = Duration::from_secs(5);
/// The longest of those pauses; each is twice the one before.
const LONGEST_PAUSE: Duration = Duration::from_secs(60);

pub(crate) fn spawn(inner: &Arc<Inner>, machine: &Arc<Machine>) {
    let inner = Arc::clone(inner);
    let machine = Arc::clone(machine);
    tokio::spawn(async move {
        let tasks = machine.tasks.clone();
        let follow = async {
            tokio::join!(
                follow_projects(&inner, &machine),
                follow_view(&inner, &machine),
                own_conversations::watch(&inner, &machine),
            );
        };
        tasks.run_until_cancelled(follow).await;
    });
}

async fn follow_projects(inner: &Arc<Inner>, machine: &Arc<Machine>) {
    let mut tick = rechecks();
    loop {
        tick.tick().await;
        let missing = machine.missing_projects();
        if missing.is_empty() || !folder_checks::is_any_back(missing, &inner.rules()).await {
            continue;
        }
        tracing::info!(instance = %inner.spec.id, "a missing shared folder is back; applying the shared folders again");
        prepare::apply_shares_or_warn(inner, machine, shares::VIEW_LIVE_LIMIT).await;
    }
}

async fn follow_view(inner: &Arc<Inner>, machine: &Arc<Machine>) {
    let mut view = machine.view.subscribe();
    let mut tick = rechecks();
    let mut pauses = Pauses::default();
    loop {
        let seen = view.borrow_and_update().clone();
        let ConversationMount::Failed(problem) = seen.mount else {
            if view.changed().await.is_err() {
                return;
            }
            continue;
        };
        match problem.kind {
            MountProblemKind::FolderUnavailable => {
                tick.tick().await;
                if !shares::is_view_back(&inner.share_inputs()).await {
                    continue;
                }
            }
            // Also while Linux still copies conversations in use into the view.
            MountProblemKind::NotMounted => {
                let pause = pauses.before_retry(problem, seen.mounts);
                tokio::select! {
                    () = tokio::time::sleep(pause) => {}
                    changed = view.changed() => {
                        if changed.is_err() {
                            return;
                        }
                        continue;
                    }
                }
            }
        }
        tracing::info!(instance = %inner.spec.id, "trying again to mount the conversation view");
        prepare::apply_shares_or_warn(inner, machine, shares::VIEW_LIVE_LIMIT).await;
    }
}

/// At once, then every [`RECHECK`].
fn rechecks() -> Interval {
    let mut tick = tokio::time::interval(RECHECK);
    tick.set_missed_tick_behavior(MissedTickBehavior::Delay);
    tick
}

/// The pauses between the tries to mount a view that Linux did not mount.
#[derive(Default)]
struct Pauses {
    /// Why it was not mounted the last time, and how often it had been mounted by then.
    last: Option<(MountProblem, u64)>,
    tries: u32,
}

impl Pauses {
    /// They begin anew with another problem, and once the view was mounted in between.
    fn before_retry(&mut self, problem: MountProblem, mounts: u64) -> Duration {
        let now = Some((problem, mounts));
        if self.last != now {
            self.last = now;
            self.tries = 0;
        }
        let pause = pause_after(self.tries);
        self.tries = self.tries.saturating_add(1);
        pause
    }
}

fn pause_after(tries: u32) -> Duration {
    RECHECK.saturating_mul(1 << tries.min(8)).min(LONGEST_PAUSE)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_view_that_is_not_mounted_is_tried_again_less_and_less_often() {
        let pauses: Vec<u64> = (0..7).map(|tries| pause_after(tries).as_secs()).collect();
        assert_eq!(pauses, [5, 10, 20, 40, 60, 60, 60]);
        assert_eq!(pause_after(u32::MAX), LONGEST_PAUSE);
    }

    #[test]
    fn the_pauses_begin_anew_with_another_problem_or_mount() {
        let problem = |detail: &str| MountProblem {
            kind: MountProblemKind::NotMounted,
            detail: detail.to_owned(),
        };
        let mut pauses = Pauses::default();
        let mut next =
            |detail: &str, mounts| pauses.before_retry(problem(detail), mounts).as_secs();
        assert_eq!(
            [next("busy", 0), next("busy", 0), next("busy", 0)],
            [5, 10, 20]
        );
        assert_eq!([next("refused", 0), next("refused", 0)], [5, 10]);
        assert_eq!([next("refused", 1), next("refused", 1)], [5, 10]);
    }
}
