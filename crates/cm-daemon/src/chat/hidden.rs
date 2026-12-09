//! The conversations no account's list shows: the crew's, its goals' and its members'
//! (`docs/crew.md`). The crew says which they are; `chat.list`, `chat.listChanged`, the phones'
//! lists, `conversations.index` and `conversations.origins` leave them out. Watching and
//! commanding them works as for any.

use std::collections::HashSet;
use std::sync::{Arc, PoisonError, RwLock};
use std::time::Duration;

use jiff::Timestamp;
use tokio::sync::watch;

#[derive(Default)]
pub(crate) struct Hidden {
    sessions: RwLock<Sessions>,
    left: RwLock<Left>,
    /// The crew has not said yet which they are, as just after the daemon started.
    is_awaited: watch::Sender<bool>,
}

/// What opened in a worktree of the crew's before each of its conversations was kept as it
/// opened: some were kept nowhere and showed.
#[derive(Default)]
pub(crate) struct Left {
    /// The crew's tasks and goals, which its worktrees are named after.
    pub(crate) ids: HashSet<String>,
    /// Nothing that went on later is one of them.
    pub(crate) before: Option<Timestamp>,
}

impl Left {
    /// `worktree`: the name of the one it started in.
    fn holds(&self, worktree: &str, updated_at: Timestamp) -> bool {
        self.before.is_some_and(|before| updated_at < before)
            && worktree.starts_with("cm-")
            && worktree
                .rsplit_once('-')
                .is_some_and(|(_, id)| self.ids.contains(id))
    }
}

/// The worktrees in `.claude/worktrees` that `folder` is in, the outermost first: a repository
/// may itself be in one.
fn worktrees_of(folder: &str) -> impl Iterator<Item = &str> {
    let mut parts = folder.split(['/', '\\']);
    std::iter::from_fn(move || {
        loop {
            let part = parts.next()?;
            if part == ".claude" && parts.clone().next() == Some("worktrees") {
                return parts.nth(1);
            }
        }
    })
}

#[derive(Default)]
struct Sessions {
    members: HashSet<String>,
    /// The goals' 駕駛員 conversations.
    leads: HashSet<String>,
    all: Arc<HashSet<String>>,
}

impl Sessions {
    fn tell(&mut self) {
        let all = self.members.iter().chain(&self.leads);
        self.all = Arc::new(all.cloned().collect());
    }
}

impl Hidden {
    /// The crew will say which they are ([`Self::told`]).
    pub(crate) fn wait(&self) {
        self.is_awaited.send_replace(true);
    }

    /// The crew said all it knows.
    pub(crate) fn told(&self) {
        self.is_awaited.send_replace(false);
    }

    /// Whether the crew said which they are, within `wait`.
    pub(crate) async fn until_told(&self, wait: Duration) -> bool {
        let mut awaited = self.is_awaited.subscribe();
        let told = awaited.wait_for(|is_awaited| !is_awaited);
        matches!(tokio::time::timeout(wait, told).await, Ok(Ok(_)))
    }

    /// Whether a session that is not hidden is known to be none of the crew's.
    pub(crate) fn is_told(&self) -> bool {
        !*self.is_awaited.borrow()
    }

    /// `session` is a crew member's: hidden from now on.
    pub(crate) fn add_member(&self, session: &str) {
        let mut kept = self
            .sessions
            .write()
            .unwrap_or_else(PoisonError::into_inner);
        if kept.members.insert(session.to_ascii_lowercase()) {
            kept.tell();
        }
    }

    /// From now on exactly `sessions` are the goals' 駕駛員 conversations (`crate::crew::lead`).
    pub(crate) fn set_leads(&self, sessions: HashSet<String>) {
        let mut kept = self
            .sessions
            .write()
            .unwrap_or_else(PoisonError::into_inner);
        kept.leads = sessions;
        kept.tell();
    }

    /// What an earlier version of the app may have kept nowhere.
    pub(crate) fn set_left(&self, left: Left) {
        *self.left.write().unwrap_or_else(PoisonError::into_inner) = left;
    }

    /// Whether a conversation that started in `folder`, in `worktree` when that is told apart,
    /// and went on last at `updated_at` is one of those ([`Left`]). Hidden as any from then on.
    pub(crate) fn is_left(
        &self,
        session: &str,
        folder: &str,
        worktree: Option<&str>,
        updated_at: Timestamp,
    ) -> bool {
        let left = self.left.read().unwrap_or_else(PoisonError::into_inner);
        let is_left = worktree
            .into_iter()
            .chain(worktrees_of(folder))
            .any(|worktree| left.holds(worktree, updated_at));
        drop(left);
        if is_left {
            self.add_member(session);
        }
        is_left
    }

    pub(crate) fn is_hidden(&self, session: &str) -> bool {
        self.all().contains(session)
    }

    /// Every hidden session now, for a list that checks many.
    pub(crate) fn all(&self) -> Arc<HashSet<String>> {
        Arc::clone(
            &self
                .sessions
                .read()
                .unwrap_or_else(PoisonError::into_inner)
                .all,
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hides_the_members_and_exactly_the_goals_conversations_last_given() {
        let hidden = Hidden::default();
        hidden.add_member("M");
        hidden.set_leads(HashSet::from(["a".to_owned(), "l".to_owned()]));
        assert!(hidden.is_hidden("a") && hidden.is_hidden("l") && hidden.is_hidden("m"));
        hidden.set_leads(HashSet::from(["l".to_owned()]));
        assert!(!hidden.is_hidden("a"));
        assert!(hidden.is_hidden("m"), "a member's stays");
        assert_eq!(hidden.all().len(), 2);
    }

    #[test]
    fn until_the_crew_said_which_they_are_no_session_is_known_to_be_anothers() {
        let hidden = Hidden::default();
        assert!(hidden.is_told(), "nothing is to come");
        hidden.wait();
        assert!(!hidden.is_told());
        hidden.told();
        assert!(hidden.is_told());
    }

    #[tokio::test(start_paused = true)]
    async fn what_asks_for_them_waits_until_the_crew_said_which_they_are() {
        let hidden = Arc::new(Hidden::default());
        let wait = Duration::from_secs(10);
        assert!(hidden.until_told(wait).await);
        hidden.wait();
        assert!(!hidden.until_told(wait).await);
        let asking = {
            let hidden = Arc::clone(&hidden);
            tokio::spawn(async move { hidden.until_told(wait).await })
        };
        tokio::task::yield_now().await;
        hidden.told();
        assert!(asking.await.unwrap());
    }

    #[test]
    fn what_began_in_the_crews_worktrees_before_is_hidden_by_where_it_began() {
        let hidden = Hidden::default();
        let second = |second| Timestamp::from_second(second).unwrap();
        let repo = "/Users/someone/shop/.claude/worktrees";
        let front = format!("{repo}/cm-front-taaaaa");
        assert!(
            !hidden.is_left("a", &front, None, second(1)),
            "not said yet"
        );
        hidden.set_left(Left {
            ids: HashSet::from(["taaaaa".to_owned(), "oaaaaa".to_owned()]),
            before: Some(second(100)),
        });
        assert!(hidden.is_left("A", &front, None, second(99)));
        assert!(hidden.is_hidden("a"), "by its session from then on");
        assert!(!hidden.is_left("b", &front, None, second(100)), "later");
        assert!(hidden.is_left("c", &format!("{repo}/cm-goal-oaaaaa/src"), None, second(9)));
        assert!(hidden.is_left("d", "/repo", Some("cm-front-taaaaa"), second(9)));
        assert!(hidden.is_left(
            "e",
            r"C:\shop\.claude\worktrees\cm-x-taaaaa",
            None,
            second(9)
        ));
        let nested = "/a/.claude/worktrees/b/.claude/worktrees/cm-x-oaaaaa";
        assert!(hidden.is_left("g", nested, None, second(9)));
        for folder in [
            "/Users/someone/shop",
            "/Users/someone/shop/.claude/worktrees",
            "/Users/someone/shop/.claude/worktrees/",
            "/Users/someone/shop/.claude/worktrees/front-taaaaa",
            "/Users/someone/shop/.claude/worktrees/cm-front-tbbbbb",
            "/Users/someone/worktrees/cm-front-taaaaa",
        ] {
            assert!(!hidden.is_left("f", folder, None, second(9)), "{folder}");
        }
    }
}
