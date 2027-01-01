//! What keeps an account's Claude Code from working, read once more before anything is refused
//! for it (`docs/crew.md`〈失敗〉): somebody may have signed in, or set a key, since its sign-ins
//! were read last. Read only while the account's Linux runs, which is never started for it, and
//! seldom unless the person asks: what waits for a sign-in is looked at again and again.

use std::collections::HashMap;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::Duration;

use cm_model::{InstanceId, Provider};
use cm_proto::{ClaudeEngine, CrewProblem, InstanceState, InstanceStatus};
use tokio::time::{Instant, timeout};

use crate::daemon::Daemon;
use crate::engines::standing::standing;
use crate::instance::InstanceHandle;

/// Waits before an account's sign-ins are read once more: longer each time they still do not
/// work.
const FIRST_AGAIN: Duration = Duration::from_secs(60);
const LAST_AGAIN: Duration = Duration::from_secs(5 * 60);
/// How long reading them may take.
const READ_WAIT: Duration = Duration::from_secs(10);
/// How long the account's status may take to show what was read.
const SHOWN_WAIT: Duration = Duration::from_secs(5);

/// When each account's sign-ins are read again.
#[derive(Default)]
pub(super) struct Looks(Mutex<HashMap<InstanceId, Arc<Look>>>);

#[derive(Default)]
struct Look {
    /// Held by whoever reads them; others wait for the same answer.
    reading: tokio::sync::Mutex<()>,
    /// None where the next one that asks reads them.
    again: Mutex<Option<Again>>,
}

#[derive(Clone, Copy)]
struct Again {
    at: Instant,
    wait: Duration,
}

impl Looks {
    fn of(&self, account: InstanceId) -> Arc<Look> {
        let mut looks = self.0.lock().unwrap_or_else(PoisonError::into_inner);
        Arc::clone(looks.entry(account).or_default())
    }
}

impl Look {
    fn again(&self) -> MutexGuard<'_, Option<Again>> {
        self.again.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Whether they may be read now, which then counts as done: the person may ask for another
    /// while it goes on.
    fn takes_turn(&self) -> bool {
        let now = Instant::now();
        let mut again = self.again();
        let wait = match *again {
            Some(again) if again.at > now => return false,
            Some(again) => (again.wait * 2).min(LAST_AGAIN),
            None => FIRST_AGAIN,
        };
        *again = Some(Again {
            at: now + wait,
            wait,
        });
        true
    }

    fn reset(&self) {
        *self.again() = None;
    }
}

impl super::Team {
    /// The person has something tried again with `account`: its sign-ins are read then, however
    /// lately they were.
    pub(crate) fn look_at_sign_ins(&self, account: InstanceId) {
        self.sign_in_looks.of(account).reset();
    }
}

/// What keeps `choice` from working in `account`, as [`InstanceHandle::engine_standing`] says
/// it, read once more first where something does.
pub(crate) async fn sign_in_trouble(
    daemon: &Daemon,
    account: InstanceId,
    choice: Option<ClaudeEngine>,
) -> Option<CrewProblem> {
    let handle = daemon.instances.get(account)?;
    let known = || handle.engine_standing(choice).problem;
    let problem = known()?;
    if !is_readable(&handle) {
        return Some(problem);
    }
    let look = daemon.team.sign_in_looks.of(account);
    let _reading = look.reading.lock().await;
    let problem = known()?;
    if !is_readable(&handle) || !look.takes_turn() {
        return Some(problem);
    }
    let linux = handle.account()?;
    // Whether its sign-in ended is told apart from the rest.
    linux.refresh_signed_in(1);
    let engines = match timeout(READ_WAIT, linux.read_engines()).await {
        Ok(Ok(engines)) => engines,
        Ok(Err(_)) | Err(_) => return Some(problem),
    };
    let trouble_in =
        |status: &InstanceStatus| standing(status, handle.engine_setting(), choice).problem;
    let read = InstanceStatus {
        engines: Some(Box::new(engines)),
        sign_in_ended: false,
        ..handle.status()
    };
    if let Some(problem) = trouble_in(&read) {
        return Some(problem);
    }
    // What decides without reading them goes by the status, and must not say otherwise.
    let mut status = handle.watch_status();
    let shown = status.wait_for(|status| trouble_in(status).is_none());
    let _ = timeout(SHOWN_WAIT, shown).await;
    let problem = known();
    if problem.is_none() {
        look.reset();
        tracing::info!(instance = %account, "Claude Code can work again, as its sign-ins read now");
    }
    problem
}

fn is_readable(handle: &InstanceHandle) -> bool {
    let is_running = handle.with_status(|status| status.state == InstanceState::Running);
    is_running && handle.has(Provider::Claude) && handle.account().is_some()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test(start_paused = true)]
    async fn they_are_read_ever_more_seldom_and_at_once_when_the_person_asks() {
        let looks = Looks::default();
        let account = InstanceId::generate();
        let look = looks.of(account);
        assert!(look.takes_turn());
        for wait in [60, 120, 240, 300, 300] {
            tokio::time::advance(Duration::from_secs(wait - 1)).await;
            assert!(!look.takes_turn(), "before {wait} s");
            tokio::time::advance(Duration::from_secs(1)).await;
            assert!(look.takes_turn(), "after {wait} s");
        }
        assert!(looks.of(InstanceId::generate()).takes_turn(), "another's");
        looks.of(account).reset();
        assert!(look.takes_turn());
        assert!(!look.takes_turn());
    }
}
