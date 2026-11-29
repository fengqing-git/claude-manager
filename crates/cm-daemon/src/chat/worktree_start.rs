//! The row that says a conversation started in a worktree carries the repository's default
//! branch, which the runner asks the bridge for (`repo_info`) once `claude` said `hello`. While
//! that question is out the row waits for it, at most [`REPO_WAIT`], so that it goes out once
//! and whole; without an answer it goes without the branch.

use std::time::Duration;

use cm_chat::conversation::Fact;
use tokio::time::Instant;

pub(crate) const REPO_WAIT: Duration = Duration::from_secs(10);

#[derive(Debug, Default)]
pub(crate) struct StartRow {
    has_asked: bool,
    /// The question out, and until when the row waits for it.
    asking: Option<(String, Instant)>,
    default_branch: Option<String>,
    held: Option<Fact>,
}

impl StartRow {
    pub(crate) fn wants_repo(&self) -> bool {
        !self.has_asked
    }

    pub(crate) fn asked_repo(&mut self, request_id: String, now: Instant) {
        self.has_asked = true;
        self.asking = Some((request_id, now + REPO_WAIT));
    }

    /// The bridge answered `request_id`: the row, when it waited.
    pub(crate) fn answered(
        &mut self,
        request_id: &str,
        default_branch: Option<&str>,
    ) -> Option<Fact> {
        if self
            .asking
            .as_ref()
            .is_none_or(|(asked, _)| asked != request_id)
        {
            return None;
        }
        self.asking = None;
        self.default_branch = default_branch.map(str::to_owned);
        self.release()
    }

    pub(crate) fn due(&self) -> Option<Instant> {
        self.held.as_ref()?;
        self.asking.as_ref().map(|(_, until)| *until)
    }

    /// The row, once it waited long enough.
    pub(crate) fn expire(&mut self, now: Instant) -> Option<Fact> {
        let (_, until) = self.asking.as_ref()?;
        if *until > now {
            return None;
        }
        self.asking = None;
        self.release()
    }

    /// The row to go out now, or none while it waits for the branch.
    pub(crate) fn announce(&mut self, fact: Fact) -> Option<Fact> {
        self.held = Some(fact);
        if self.asking.is_some() {
            return None;
        }
        self.release()
    }

    fn release(&mut self) -> Option<Fact> {
        let mut fact = self.held.take()?;
        if let Fact::StartedInWorktree { default_branch, .. } = &mut fact {
            default_branch.clone_from(&self.default_branch);
        }
        Some(fact)
    }
}

#[cfg(test)]
mod tests {
    use cm_proto::chat::WorktreeChange;

    use super::*;

    fn row() -> Fact {
        Fact::StartedInWorktree {
            change: WorktreeChange::Created,
            name: "feat".into(),
            branch: None,
            base: None,
            default_branch: None,
        }
    }

    fn branch_of(fact: Option<Fact>) -> Option<Option<String>> {
        match fact? {
            Fact::StartedInWorktree { default_branch, .. } => Some(default_branch),
            _ => None,
        }
    }

    #[tokio::test(start_paused = true)]
    async fn waits_for_the_default_branch_while_it_is_asked() {
        let mut start = StartRow::default();
        assert!(start.wants_repo());
        start.asked_repo("r-1".into(), Instant::now());
        assert!(!start.wants_repo(), "once");
        assert!(start.announce(row()).is_none());
        assert_eq!(start.due(), Some(Instant::now() + REPO_WAIT));
        assert!(
            start.answered("r-0", Some("main")).is_none(),
            "someone else's"
        );
        assert_eq!(
            branch_of(start.answered("r-1", Some("main"))),
            Some(Some("main".into()))
        );
        assert_eq!(start.due(), None);
    }

    #[tokio::test(start_paused = true)]
    async fn goes_without_the_branch_when_none_comes() {
        let mut start = StartRow::default();
        start.asked_repo("r-1".into(), Instant::now());
        assert!(start.announce(row()).is_none());
        assert!(start.expire(Instant::now()).is_none());
        tokio::time::advance(REPO_WAIT).await;
        assert_eq!(branch_of(start.expire(Instant::now())), Some(None));
        let mut known = StartRow::default();
        known.asked_repo("r-1".into(), Instant::now());
        assert!(known.answered("r-1", Some("trunk")).is_none(), "no row yet");
        assert_eq!(
            branch_of(known.announce(row())),
            Some(Some("trunk".into())),
            "an answer that came first"
        );
        assert_eq!(
            branch_of(StartRow::default().announce(row())),
            Some(None),
            "never asked"
        );
    }
}
