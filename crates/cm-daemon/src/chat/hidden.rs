//! The conversations no account's list shows: those a team owns (`docs/role-teams.md`
//! 〈不出現在帳號頁〉), its 監工 main conversations and its tasks' sessions. `crate::lead` says
//! which they are; `chat.list`, `chat.listChanged`, the phones' lists, `conversations.index`
//! and `conversations.origins` leave them out. Watching and commanding them works as for any.

use std::collections::HashSet;
use std::sync::{Arc, PoisonError, RwLock};

#[derive(Default)]
pub(crate) struct Hidden {
    sessions: RwLock<Arc<HashSet<String>>>,
}

impl Hidden {
    /// From now on exactly `sessions` are hidden.
    pub(crate) fn set(&self, sessions: HashSet<String>) {
        *self
            .sessions
            .write()
            .unwrap_or_else(PoisonError::into_inner) = Arc::new(sessions);
    }

    pub(crate) fn is_hidden(&self, session: &str) -> bool {
        self.all().contains(session)
    }

    /// Every hidden session now, for a list that checks many.
    pub(crate) fn all(&self) -> Arc<HashSet<String>> {
        Arc::clone(&self.sessions.read().unwrap_or_else(PoisonError::into_inner))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hides_exactly_what_it_was_last_given() {
        let hidden = Hidden::default();
        assert!(!hidden.is_hidden("a"));
        hidden.set(HashSet::from(["a".to_owned(), "b".to_owned()]));
        assert!(hidden.is_hidden("a") && hidden.is_hidden("b"));
        hidden.set(HashSet::from(["b".to_owned()]));
        assert!(!hidden.is_hidden("a"));
        assert_eq!(hidden.all().len(), 1);
    }
}
