//! The conversations no account's list shows: the crew's, its goals' and its members'
//! (`docs/crew.md`). The crew says which they are; `chat.list`, `chat.listChanged`, the phones'
//! lists, `conversations.index` and `conversations.origins` leave them out. Watching and
//! commanding them works as for any.

use std::collections::HashSet;
use std::sync::{Arc, PoisonError, RwLock};

#[derive(Default)]
pub(crate) struct Hidden {
    sessions: RwLock<Sessions>,
}

#[derive(Default)]
struct Sessions {
    members: HashSet<String>,
    /// The goals' 監工 conversations.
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

    /// From now on exactly `sessions` are the goals' 監工 conversations (`crate::crew::lead`).
    pub(crate) fn set_leads(&self, sessions: HashSet<String>) {
        let mut kept = self
            .sessions
            .write()
            .unwrap_or_else(PoisonError::into_inner);
        kept.leads = sessions;
        kept.tell();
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
}
