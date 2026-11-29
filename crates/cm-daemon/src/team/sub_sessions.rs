//! Sub-sessions Claude opened itself in each account, while they are open. The app marks
//! their `terminal.attach` (`AttachParams::sub_session`); they count toward the account's task
//! limit together with its tasks (`docs/delegation.md`〈上限〉).

use std::collections::HashMap;
use std::sync::{Arc, Mutex, PoisonError};

use cm_model::InstanceId;

#[derive(Debug, Default)]
pub(crate) struct SubSessions {
    open: Mutex<HashMap<InstanceId, usize>>,
}

impl SubSessions {
    /// Counts one more in `account` until the guard is dropped.
    pub(crate) fn open(self: &Arc<Self>, account: InstanceId) -> SubSessionGuard {
        *self.lock().entry(account).or_default() += 1;
        SubSessionGuard {
            sessions: Arc::clone(self),
            account,
        }
    }

    pub(crate) fn count(&self, account: InstanceId) -> usize {
        self.lock().get(&account).copied().unwrap_or(0)
    }

    fn lock(&self) -> std::sync::MutexGuard<'_, HashMap<InstanceId, usize>> {
        self.open.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

/// One open sub-session, counted for as long as it lives.
#[derive(Debug)]
pub(crate) struct SubSessionGuard {
    sessions: Arc<SubSessions>,
    account: InstanceId,
}

impl Drop for SubSessionGuard {
    fn drop(&mut self) {
        let mut open = self.sessions.lock();
        if let Some(count) = open.get_mut(&self.account) {
            *count = count.saturating_sub(1);
            if *count == 0 {
                open.remove(&self.account);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn counts_each_account_while_its_sub_sessions_are_open() {
        let sessions = Arc::new(SubSessions::default());
        let (work, home) = (InstanceId::generate(), InstanceId::generate());
        let first = sessions.open(work);
        let second = sessions.open(work);
        let other = sessions.open(home);
        assert_eq!((sessions.count(work), sessions.count(home)), (2, 1));
        drop(first);
        assert_eq!(sessions.count(work), 1);
        drop((second, other));
        assert_eq!((sessions.count(work), sessions.count(home)), (0, 0));
        assert!(sessions.lock().is_empty(), "nothing left behind");
    }
}
