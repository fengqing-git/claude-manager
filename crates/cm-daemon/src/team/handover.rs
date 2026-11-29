//! What a worker reads when it takes over a task someone else worked on
//! (`docs/delegation.md`〈額度與自動調度〉): it works in the same worktree and branch, so every
//! commit and every uncommitted change is there; from one account to another it also goes on
//! in the same conversation, which the accounts share. Without that conversation it gets a
//! brief instead: the task, what was done, and where to look.

use cm_proto::TeamHandoverCause;

/// What a message starts with when the work was handed over.
pub(super) const HANDED_OVER: &str = "[Handed over";

/// Why the work changed hands, for the worker.
pub(super) fn reason(cause: Option<TeamHandoverCause>) -> &'static str {
    match cause {
        Some(TeamHandoverCause::WeeklyLimit) => "it reached its weekly usage limit",
        Some(TeamHandoverCause::FiveHourLimit) => "it reached its 5-hour usage limit",
        Some(TeamHandoverCause::Failures) => "its runs kept failing",
        Some(TeamHandoverCause::SignInEnded) => "its Claude Code sign-in ended",
        Some(TeamHandoverCause::MemberHeld) => "the user paused it",
        Some(TeamHandoverCause::MemberRemoved) => "it left the role",
        Some(TeamHandoverCause::Unavailable) => "it could not run",
        Some(TeamHandoverCause::Rerouted) => {
            "its role had nobody who could take it, so it moved to another role"
        }
        Some(TeamHandoverCause::Escalated) => {
            "its work was sent back twice, so another member takes it on"
        }
        None => "the task was handed to someone else",
    }
}

/// The first message of a run that goes on in the earlier worker's conversation.
pub(super) fn resumed(
    from: &str,
    to: &str,
    cause: Option<TeamHandoverCause>,
    base: &str,
) -> String {
    format!(
        "{HANDED_OVER} from {from} to {to}] {from} worked on this task until {reason}. You are \
         {to} and take over from here, in this same conversation: everything above is its \
         work. You are in the same worktree and on the same branch, so its commits and any \
         uncommitted changes are all there. Start with `git status` and `git log --oneline \
         {base}..HEAD` to see where it stopped, then go on with the task; commit as yourself.",
        reason = reason(cause),
        base = short(base),
    )
}

/// The brief of a run that starts over in the earlier worker's worktree, before the task.
pub(super) fn brief(
    from: Option<&str>,
    cause: Option<TeamHandoverCause>,
    base: &str,
    report: Option<&str>,
) -> String {
    let from = from.unwrap_or("Another worker");
    let mut text = format!(
        "{HANDED_OVER}] {from} worked on this task before ({reason}); its conversation could \
         not come along, but its work did: you are in the same worktree and on the same branch, \
         with its commits and any uncommitted changes as it left them. Start with `git status` \
         and `git log --oneline {base}..HEAD` to see where it stopped, then finish the task \
         without redoing what is done.",
        reason = reason(cause),
        base = short(base),
    );
    // A run that ended on a limit or a sign-in left that message, not a report.
    if let Some(report) =
        report.filter(|report| super::cause::of_claude_line(from, report).is_none())
    {
        text.push_str("\n\n## Its last report\n\n");
        text.push_str(report);
    }
    text
}

fn short(commit: &str) -> &str {
    commit.get(..12).unwrap_or(commit)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_resumed_handover_says_who_where_and_how_to_find_the_state() {
        let text = resumed(
            "Ultra",
            "Tim",
            Some(TeamHandoverCause::WeeklyLimit),
            "0123456789abcdef0123",
        );
        assert!(text.starts_with("[Handed over from Ultra to Tim]"));
        assert!(text.contains("weekly usage limit"));
        assert!(text.contains("git log --oneline 0123456789ab..HEAD"));
        assert!(text.contains("uncommitted changes are all there"));
    }

    #[test]
    fn a_brief_carries_the_last_report() {
        let text = brief(Some("Ultra"), None, "abc", Some("Did half of it."));
        assert!(text.starts_with(HANDED_OVER));
        assert!(text.contains("could not come along"));
        assert!(text.ends_with("## Its last report\n\nDid half of it."));
        assert!(brief(None, None, "abc", None).contains("Another worker"));
        let limited = brief(
            Some("Ultra"),
            None,
            "abc",
            Some("You've hit your weekly limit"),
        );
        assert!(!limited.contains("Its last report"), "{limited}");
    }
}
