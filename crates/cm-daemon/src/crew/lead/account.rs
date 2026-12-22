//! What the leads ask of an account: whether it can take a conversation now, whether its
//! conversations are in the one library, whether Claude Code would ask it whose one is, and the
//! mode its Claude Code starts in.

use cm_model::InstanceId;
use cm_proto::chat::PermissionModeId;
use cm_proto::{ClaudeEngine, CrewProblem, InstanceState};
use jiff::Timestamp;

use crate::chat::session_owner::{self, Crossing, Taker};
use crate::crew::lead_port::LeadGoal;
use crate::daemon::Daemon;
use crate::team::SubSessionGuard;

/// What keeps the engine `choice` comes to from working there, when that is known.
pub(super) fn trouble(
    daemon: &Daemon,
    account: InstanceId,
    choice: Option<ClaudeEngine>,
) -> Option<CrewProblem> {
    daemon
        .instances
        .get(account)?
        .engine_standing(choice)
        .problem
}

/// What the goal's conversation goes on with under the account that ran it last: it never moves
/// to another sign-in by itself.
pub(super) async fn last_engine(
    daemon: &Daemon,
    goal: &LeadGoal,
    account: InstanceId,
) -> Option<ClaudeEngine> {
    let session = goal
        .session
        .as_deref()
        .filter(|_| goal.lead == Some(account))?;
    let last = daemon
        .chat
        .surroundings
        .engines
        .last(account, session)
        .await?;
    let handle = daemon.instances.get(account)?;
    Some(
        handle.with_status(|status| match status.engines.as_deref() {
            Some(engines) => engines.goes_on_with(last),
            None => last,
        }),
    )
}

/// Whose limits and troubles the lead's are.
pub(super) fn key(daemon: &Daemon, lead: &super::pick::Lead) -> super::limits::Key {
    let is_second = daemon
        .instances
        .get(lead.account)
        .is_some_and(|handle| handle.engine_standing(lead.engine).is_second);
    (lead.account, is_second)
}

pub(super) fn is_gone(daemon: &Daemon, account: InstanceId) -> bool {
    daemon.instances.get(account).is_none()
}

/// Whether its Linux runs.
pub(super) fn is_up(daemon: &Daemon, account: InstanceId) -> bool {
    daemon
        .instances
        .get(account)
        .is_some_and(|handle| handle.with_status(|status| status.state == InstanceState::Running))
}

/// Whether its Linux runs, or starts already.
pub(super) fn is_up_soon(daemon: &Daemon, account: InstanceId) -> bool {
    daemon.instances.get(account).is_some_and(|handle| {
        handle.with_status(|status| {
            matches!(
                status.state,
                InstanceState::Running | InstanceState::Starting { .. }
            )
        })
    })
}

/// Whether its Linux stops now, or has.
pub(super) fn is_stopping(daemon: &Daemon, account: InstanceId) -> bool {
    daemon.instances.get(account).is_some_and(|handle| {
        handle.with_status(|status| {
            matches!(
                status.state,
                InstanceState::Stopping | InstanceState::Stopped | InstanceState::Deleting
            )
        })
    })
}

/// Until when the usage readings say it is at a limit.
pub(super) fn limited_until(
    daemon: &Daemon,
    account: InstanceId,
    now: Timestamp,
) -> Option<Timestamp> {
    daemon
        .team
        .usage_of(account, now)
        .into_iter()
        .filter(|window| window.is_limited && window.limited_until > now)
        .map(|window| window.limited_until)
        .max()
}

/// Counts a run toward its account's limit of work at once (`task_limit`) while the guard lives,
/// as Claude's own sub-sessions count: a lead's conversations and the account's tasks share it.
pub(super) fn count_run(daemon: &Daemon, account: InstanceId) -> SubSessionGuard {
    daemon.team.open_sub_session(account)
}

/// Whether its conversations are in the one library every account shares.
async fn is_synced(daemon: &Daemon, account: InstanceId) -> bool {
    let is_on = daemon.preferences.borrow().conversation_sync;
    is_on
        && crate::resolve::instance(daemon, &account.to_string())
            .await
            .is_ok_and(|instance| instance.sync_host_sessions)
}

/// Whether what `from` ran is in the one library `to` reads.
pub(super) async fn are_synced(daemon: &Daemon, from: Option<InstanceId>, to: InstanceId) -> bool {
    let is_from_synced = match from {
        Some(from) => is_synced(daemon, from).await,
        None => true,
    };
    is_from_synced && is_synced(daemon, to).await
}

/// Whether `to` can take up `session`, which `from` ran: from the one library, and only once
/// its record is there (Claude Code goes on with none it cannot read). For the account that ran
/// it, [`super::missing`] tells. Whose the conversation is comes after ([`crossing`]).
pub(super) async fn can_take_up(
    daemon: &Daemon,
    session: &str,
    from: Option<InstanceId>,
    to: InstanceId,
) -> bool {
    if from == Some(to) {
        return true;
    }
    are_synced(daemon, from, to).await && crate::chat::has_record_here(daemon, to, session).await
}

/// How `lead` comes to `session`, which the goal's lead before ran: Claude Code asks whose it is
/// when its record names another sign-in than the one `lead` runs as (`chat::session_owner`).
pub(super) async fn crossing(
    daemon: &Daemon,
    session: &str,
    goal: &LeadGoal,
    lead: &super::pick::Lead,
) -> Crossing {
    let taker = Taker {
        account: lead.account,
        choice: lead.engine,
        last: None,
    };
    session_owner::crossing(daemon, session, taker, goal.lead).await
}

/// How a lead's Claude Code starts: with full access (`--dangerously-skip-permissions`) on every
/// start, resume and handover (owner decision of 2026-11-30), and the mode it falls back to when
/// the account's organization disables full access (`permissions.disableBypassPermissionsMode`):
/// the mode the account's own new conversations start in, never full access, so that the lead
/// still starts.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) struct LeadMode {
    pub(super) mode: PermissionModeId,
    pub(super) fallback: Option<PermissionModeId>,
}

pub(super) fn mode(daemon: &Daemon, account: InstanceId) -> LeadMode {
    let instance = cm_proto::chat::InstanceId::from(account.as_uuid());
    launch_mode(daemon.chat.known.of(instance).desktop_mode)
}

fn launch_mode(desktop_mode: Option<PermissionModeId>) -> LeadMode {
    LeadMode {
        mode: PermissionModeId::Bypass,
        fallback: match desktop_mode {
            Some(PermissionModeId::Bypass | PermissionModeId::Unknown) | None => None,
            mode => mode,
        },
    }
}

#[cfg(test)]
mod tests {
    use cm_chat::wire::Ready;
    use cm_proto::chat::PermissionModeId;

    use super::launch_mode;
    use crate::chat::launch::claude_args;
    use crate::chat::runners::{LaunchChoice, LaunchStart};

    fn args(desktop_mode: Option<PermissionModeId>) -> Vec<String> {
        let mode = launch_mode(desktop_mode);
        let ready = Ready {
            plugin_dir: None,
            plugin_dirs: Vec::new(),
            rendezvous: "r".into(),
            cli: Some("2.1.332".into()),
            marketplace: None,
            claimed: false,
        };
        let start = LaunchStart::Resume {
            session: "33333333-2222-4333-8444-555555555555".into(),
        };
        let choice = LaunchChoice {
            mode: Some(mode.mode),
            ..LaunchChoice::default()
        };
        claude_args(&ready, &start, &choice, mode.fallback)
    }

    fn settings(args: &[String]) -> serde_json::Value {
        let at = args.iter().position(|arg| arg == "--settings").unwrap();
        serde_json::from_str(&args[at + 1]).unwrap()
    }

    #[test]
    fn a_lead_always_starts_with_full_access() {
        for desktop_mode in [
            None,
            Some(PermissionModeId::Default),
            Some(PermissionModeId::Plan),
            Some(PermissionModeId::Bypass),
            Some(PermissionModeId::Unknown),
        ] {
            let args = args(desktop_mode);
            assert!(
                args.iter()
                    .any(|arg| arg == "--dangerously-skip-permissions"),
                "{desktop_mode:?}: {args:?}"
            );
            assert!(!args.iter().any(|arg| arg == "--permission-mode"));
            assert_eq!(
                settings(&args)["skipDangerousModePermissionPrompt"],
                serde_json::json!(true),
                "no confirmation nobody would answer"
            );
        }
    }

    #[test]
    fn a_lead_whose_organization_disables_full_access_falls_back_to_the_accounts_mode() {
        assert_eq!(
            settings(&args(Some(PermissionModeId::AcceptEdits)))["permissions"],
            serde_json::json!({"defaultMode": "acceptEdits"})
        );
        assert_eq!(
            settings(&args(Some(PermissionModeId::Auto)))["permissions"]["defaultMode"],
            "auto"
        );
        for desktop_mode in [
            None,
            Some(PermissionModeId::Bypass),
            Some(PermissionModeId::Unknown),
        ] {
            assert!(
                settings(&args(desktop_mode)).get("permissions").is_none(),
                "{desktop_mode:?}: Claude Code's own fallback, never full access"
            );
        }
    }
}
