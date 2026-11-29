//! Which side an account's list is read on (`docs/conversation-sync.md` 〈對話列表〉): this
//! computer's copies while Linux reads them through its conversation view, or would at its next
//! start; Linux's own disk while it runs without the view, since its Claude Code uses that then.
//! Pure.

use cm_instance::ConversationMount;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum ReadOn {
    /// The library's folders the view shows, and the account's own folder.
    Host,
    /// What Linux lists of its own disk, or the last list it gave.
    Guest,
}

/// `is_sync_wanted`: conversation sync is on for every account and for this one. `mount`: the
/// view as Linux last mounted it, `None` while Linux does not run or cannot say.
pub(super) fn read_on(is_sync_wanted: bool, mount: Option<&ConversationMount>) -> ReadOn {
    match mount {
        Some(ConversationMount::Mounted(_)) => ReadOn::Host,
        Some(
            ConversationMount::Pending | ConversationMount::Off | ConversationMount::Failed(_),
        ) => ReadOn::Guest,
        None if is_sync_wanted => ReadOn::Host,
        None => ReadOn::Guest,
    }
}

#[cfg(test)]
mod tests {
    use std::path::PathBuf;

    use cm_conversations::Rules;
    use cm_instance::{ConversationLayout, MountProblem, MountProblemKind};

    use super::*;

    fn mounted() -> ConversationMount {
        ConversationMount::Mounted(ConversationLayout {
            library: PathBuf::from("/Users/me/.claude/projects"),
            private: PathBuf::from("/data/instances/1/conversations"),
            rules: Rules::new(Vec::new()),
        })
    }

    fn failed() -> ConversationMount {
        ConversationMount::Failed(MountProblem {
            kind: MountProblemKind::NotMounted,
            detail: "mount failed".into(),
        })
    }

    #[test]
    fn a_running_account_is_read_where_its_claude_code_reads() {
        for is_sync_wanted in [true, false] {
            assert_eq!(read_on(is_sync_wanted, Some(&mounted())), ReadOn::Host);
            for unmounted in [ConversationMount::Pending, ConversationMount::Off, failed()] {
                assert_eq!(
                    read_on(is_sync_wanted, Some(&unmounted)),
                    ReadOn::Guest,
                    "{unmounted:?}, sync wanted: {is_sync_wanted}"
                );
            }
        }
    }

    #[test]
    fn a_stopped_account_is_read_where_it_will_read_next() {
        assert_eq!(read_on(true, None), ReadOn::Host);
        assert_eq!(read_on(false, None), ReadOn::Guest);
    }
}
