//! Having git look through every file of a worktree: `git diff <commit> --`, `ls-files --others`,
//! `status`. Through a shared folder that is a round trip a file, and a dozen of them at once kept
//! a sandbox so busy that nothing else in it could start. So only a few run at once
//! (`look_line.rs`), and git is not asked again what it answered while nothing changed since.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::{Duration, Instant, SystemTime};

use cm_model::InstanceId;

use super::Site;
use super::held::{Held, has_kept_settings, held};
use super::look_line::{Line, Turn, Urgency};
use crate::team::git::Ran;

/// A sandbox may see a file as it was for a second after it changed on this computer: what git
/// found in a worktree counts for later only when nothing in it had changed for this long.
const SETTLED: Duration = if cfg!(test) {
    Duration::from_millis(100)
} else {
    Duration::from_secs(3)
};
/// What is not seen from this computer, the git settings in the sandbox itself, counts at the
/// latest after this long.
const MAX_AGE: Duration = Duration::from_secs(10 * 60);
/// Longer answers are not kept.
const MAX_KEPT_BYTES: usize = 256 * 1024;
/// Most answers kept of one worktree.
const MAX_ANSWERS: usize = 8;

/// The turns and the answers of every worktree.
#[derive(Default)]
pub(super) struct Looks {
    lines: Mutex<HashMap<InstanceId, Arc<Line>>>,
    answers: Mutex<HashMap<PathBuf, Vec<Answer>>>,
}

/// What git said of one worktree.
struct Answer {
    /// Whose sandbox it ran in: the git settings there count too.
    account: InstanceId,
    command: Vec<String>,
    ran: Arc<Ran>,
    began: Instant,
    /// What the worktree held, when git saw all of it.
    holds: Option<u64>,
}

/// When something was asked about a worktree, and what it held then.
pub(super) struct Asked {
    at: Instant,
    held: Option<Held>,
}

impl Asked {
    /// Whether `answer` says how the worktree was when this was asked, or later.
    fn is_met_by(&self, answer: &Answer) -> bool {
        let is_same = || {
            self.held
                .is_some_and(|held| answer.holds == Some(held.mark))
        };
        answer.began >= self.at || (is_same() && answer.began.elapsed() < MAX_AGE)
    }
}

/// Whether a sandbox sees the worktree as it was `held` here, from `now` on.
fn is_settled(held: &Held, now: SystemTime) -> bool {
    now.duration_since(held.changed)
        .is_ok_and(|since| since >= SETTLED)
}

fn locked<T>(kept: &Mutex<T>) -> MutexGuard<'_, T> {
    // Each change leaves it consistent, even if a holder panicked.
    kept.lock().unwrap_or_else(PoisonError::into_inner)
}

impl Looks {
    async fn turn(&self, account: InstanceId, worktree: &Path, urgency: Urgency) -> Turn {
        let line = Arc::clone(locked(&self.lines).entry(account).or_default());
        line.turn(worktree, urgency).await
    }

    /// How many wait for a turn.
    #[cfg(test)]
    pub(super) fn waiting(&self) -> usize {
        locked(&self.lines)
            .values()
            .map(|line| line.waiting())
            .sum()
    }

    fn answer(
        &self,
        account: InstanceId,
        worktree: &Path,
        command: &[&str],
        asked: &Asked,
    ) -> Option<Arc<Ran>> {
        locked(&self.answers)
            .get(worktree)?
            .iter()
            .find(|answer| {
                answer.account == account && answer.command == command && asked.is_met_by(answer)
            })
            .map(|answer| Arc::clone(&answer.ran))
    }

    fn keep(&self, worktree: &Path, answer: Answer) {
        let mut answers = locked(&self.answers);
        answers.retain(|_, kept| {
            kept.retain(|answer| answer.began.elapsed() < MAX_AGE);
            !kept.is_empty()
        });
        if answer.ran.stdout.len() > MAX_KEPT_BYTES {
            return;
        }
        let kept = answers.entry(worktree.to_owned()).or_default();
        kept.retain(|old| old.account != answer.account || old.command != answer.command);
        if kept.len() >= MAX_ANSWERS {
            kept.remove(0);
        }
        kept.push(answer);
    }
}

impl Site<'_> {
    /// Before anything is asked about `worktree`: answers from then on, or of when it held the
    /// same, will do.
    pub(super) async fn asking(&self, worktree: &Path) -> Asked {
        let at = Instant::now();
        Asked {
            at,
            held: held(&self.repository, worktree).await,
        }
    }

    /// The turn to have git look through `worktree`, for what is never answered from before.
    /// Whoever has it asks for no other: neither this nor [`Self::look`].
    pub(super) async fn turn(&self, worktree: &Path) -> Turn {
        let looks = &self.repos.looks;
        looks.turn(self.account, worktree, Urgency::Waited).await
    }

    /// Whether anything in `worktree` is not committed now.
    pub(super) async fn has_uncommitted(&self, worktree: &Path) -> Result<bool, String> {
        let _turn = self.turn(worktree).await;
        Ok(!self.git().uncommitted(worktree).await?.lines.is_empty())
    }

    /// What `worktree` held when it was asked about, if git, begun at `began`, saw all of that.
    async fn seen(&self, worktree: &Path, asked: &Asked, began: SystemTime) -> Option<u64> {
        let held = asked.held.filter(|held| is_settled(held, began))?;
        has_kept_settings(&self.repository, worktree, held)
            .await
            .then_some(held.mark)
    }

    /// What `git`, which runs `command` in `worktree`, says of all its files: once its turn
    /// comes, unless what it said before will do. At once, when nothing was `asked` of them.
    pub(super) async fn look<E>(
        &self,
        worktree: &Path,
        command: &[&str],
        asked: Option<&Asked>,
        urgency: Urgency,
        git: impl Future<Output = Result<Ran, E>>,
    ) -> Result<Arc<Ran>, E> {
        let Some(asked) = asked else {
            return git.await.map(Arc::new);
        };
        let looks = &self.repos.looks;
        let known = || looks.answer(self.account, worktree, command, asked);
        if let Some(ran) = known() {
            return Ok(ran);
        }
        let _turn = looks.turn(self.account, worktree, urgency).await;
        // Whoever had the turn before may have asked the same.
        if let Some(ran) = known() {
            return Ok(ran);
        }
        let (began, now) = (Instant::now(), SystemTime::now());
        let ran = Arc::new(git.await?);
        if ran.code == Some(0) {
            let answer = Answer {
                account: self.account,
                command: command.iter().map(|arg| (*arg).to_owned()).collect(),
                ran: Arc::clone(&ran),
                began,
                holds: self.seen(worktree, asked, now).await,
            };
            looks.keep(worktree, answer);
        }
        Ok(ran)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const WORKTREE: &str = "/r/.claude/worktrees/cm-a-t0001";
    const COMMAND: [&str; 2] = ["diff", "--numstat"];

    fn answer(account: InstanceId, began: Instant, holds: Option<u64>) -> Answer {
        Answer {
            account,
            command: COMMAND.map(str::to_owned).to_vec(),
            ran: Arc::new(Ran {
                stdout: "said".into(),
                code: Some(0),
                stderr: String::new(),
            }),
            began,
            holds,
        }
    }

    fn asked(at: Instant, mark: Option<u64>) -> Asked {
        Asked {
            at,
            held: mark.map(|mark| Held {
                mark,
                changed: SystemTime::UNIX_EPOCH,
                settings: 0,
            }),
        }
    }

    #[test]
    fn an_answer_does_when_git_began_after_the_question_or_nothing_changed_since() {
        let now = Instant::now();
        let before = now.checked_sub(Duration::from_secs(60)).unwrap();
        let old = now.checked_sub(MAX_AGE).unwrap();
        let account = InstanceId::generate();
        let does = |began: Instant, holds: Option<u64>, asked: &Asked| {
            asked.is_met_by(&answer(account, began, holds))
        };
        assert!(does(now, None, &asked(before, None)));
        assert!(!does(before, None, &asked(now, None)));
        assert!(does(before, Some(1), &asked(now, Some(1))));
        assert!(!does(before, Some(1), &asked(now, Some(2))));
        assert!(
            !does(before, None, &asked(now, Some(1))),
            "git may not have seen all of it"
        );
        assert!(
            !does(old, Some(1), &asked(now, Some(1))),
            "the sandbox's own settings may have changed"
        );
    }

    #[test]
    fn what_changed_a_moment_ago_is_not_settled() {
        let now = SystemTime::now();
        let is_settled = |changed| {
            let held = Held {
                mark: 1,
                changed,
                settings: 0,
            };
            is_settled(&held, now)
        };
        assert!(is_settled(now - SETTLED));
        assert!(!is_settled(now - SETTLED / 2));
        assert!(!is_settled(now + SETTLED), "the clock was set back");
    }

    #[test]
    fn answers_are_kept_by_command_a_few_of_each_worktree() {
        let looks = Looks::default();
        let (worktree, account) = (Path::new(WORKTREE), InstanceId::generate());
        let now = Instant::now();
        let question = asked(now, None);
        let find = |command: &[&str]| looks.answer(account, worktree, command, &question);
        looks.keep(worktree, answer(account, now, None));
        assert!(find(&COMMAND).is_some());
        let another = InstanceId::generate();
        let elsewhere = looks.answer(another, worktree, &COMMAND, &question);
        assert!(elsewhere.is_none(), "another sandbox has its own settings");
        assert!(find(&["diff"]).is_none());
        for at in 0..MAX_ANSWERS {
            let mut other = answer(account, now, None);
            other.command = vec![at.to_string()];
            looks.keep(worktree, other);
        }
        assert!(find(&COMMAND).is_none(), "the oldest goes");
        assert!(find(&["0"]).is_some());

        let mut long = answer(account, now, None);
        long.ran = Arc::new(Ran {
            stdout: "x".repeat(MAX_KEPT_BYTES + 1),
            code: Some(0),
            stderr: String::new(),
        });
        looks.keep(worktree, long);
        assert!(find(&COMMAND).is_none(), "too long to keep");
    }
}
