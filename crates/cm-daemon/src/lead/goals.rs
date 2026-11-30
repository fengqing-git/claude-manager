//! A goal as the store keeps it and as clients see it: the record is the store's, what runs
//! it now (`chat`, `waiting`, the lead's name) is the run's, put together for `teams.goals` and
//! the `teams.goal` event.

use cm_model::InstanceId;
use cm_proto::chat::ChatRef;
use cm_proto::{
    ApiError, MAX_GOAL_TEXT_BYTES, MAX_GOAL_TITLE_CHARS, MAX_LEAD_CHANGES, Team, TeamGoal,
    TeamGoalState, TeamGoalWaiting, TeamLeadChange, TeamMemberName, TeamMemberRef,
};
use cm_store::TeamGoalRecord;
use jiff::Timestamp;

const ID_CHARACTERS: &[u8] = b"abcdefghijklmnopqrstuvwxyz0123456789";

/// What the run of a goal shows besides its record.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub(crate) struct Shown {
    pub(crate) chat: Option<ChatRef>,
    /// The chat host that runs `chat`.
    pub(crate) host: Option<String>,
    /// Since when a menu of Claude Code's own has held the lead's terminal, once it has for
    /// `Timing::menu`.
    pub(crate) menu_since: Option<Timestamp>,
    pub(crate) waiting: Option<TeamGoalWaiting>,
}

/// A new goal id that `is_taken` does not know.
pub(super) fn new_id(is_taken: impl Fn(&str) -> bool) -> Result<String, ApiError> {
    (0..64)
        .find_map(|_| {
            let mut random = [0u8; 5];
            getrandom::fill(&mut random).ok()?;
            let id: String = std::iter::once('o')
                .chain(random.iter().map(|byte| {
                    char::from(ID_CHARACTERS[usize::from(*byte) % ID_CHARACTERS.len()])
                }))
                .collect();
            (!is_taken(&id)).then_some(id)
        })
        .ok_or_else(|| ApiError::internal("could not make an id"))
}

/// The first message of a new goal, checked.
pub(super) fn checked_text(text: &str) -> Result<(), ApiError> {
    if text.trim().is_empty() {
        return Err(ApiError::invalid_request("say what the goal is").with_param("text", "empty"));
    }
    if text.len() > MAX_GOAL_TEXT_BYTES {
        return Err(ApiError::invalid_request(format!(
            "the first message is longer than {} KiB",
            MAX_GOAL_TEXT_BYTES / 1024
        ))
        .with_param("reason", "too_large"));
    }
    if text.contains('\0') {
        return Err(ApiError::invalid_request("the message is not valid text"));
    }
    Ok(())
}

/// A title the person gave, checked and trimmed.
pub(super) fn checked_title(title: &str) -> Result<String, ApiError> {
    let title = title.trim();
    if title.is_empty() {
        return Err(ApiError::invalid_request("the title is empty"));
    }
    if title.chars().count() > MAX_GOAL_TITLE_CHARS {
        return Err(ApiError::invalid_request(format!(
            "the title is longer than {MAX_GOAL_TITLE_CHARS} characters"
        )));
    }
    if title.chars().any(char::is_control) {
        return Err(ApiError::invalid_request(
            "the title has control characters",
        ));
    }
    Ok(title.to_owned())
}

/// A goal's title from its first message: its first line that says something, cut.
pub(super) fn title_of(text: &str) -> String {
    let line = text
        .lines()
        .map(str::trim)
        .find(|line| !line.is_empty())
        .unwrap_or_default();
    line.chars()
        .filter(|character| !character.is_control())
        .take(MAX_GOAL_TITLE_CHARS)
        .collect::<String>()
        .trim()
        .to_owned()
}

pub(super) fn state_name(state: TeamGoalState) -> &'static str {
    match state {
        TeamGoalState::Starting => "starting",
        TeamGoalState::Running => "running",
        TeamGoalState::Idle => "idle",
        TeamGoalState::WaitingLead => "waiting_lead",
    }
}

pub(super) fn state_of(name: &str) -> TeamGoalState {
    match name {
        "starting" => TeamGoalState::Starting,
        "running" => TeamGoalState::Running,
        "waiting_lead" => TeamGoalState::WaitingLead,
        _ => TeamGoalState::Idle,
    }
}

pub(super) fn changes_of(record: &TeamGoalRecord) -> Vec<TeamLeadChange> {
    serde_json::from_str(&record.lead_changes).unwrap_or_else(|error| {
        tracing::warn!(goal = record.id, %error, "a goal's lead changes can't be read; they are left out");
        Vec::new()
    })
}

/// Adds a lead change, keeping the latest [`MAX_LEAD_CHANGES`].
pub(super) fn add_change(record: &mut TeamGoalRecord, change: TeamLeadChange) {
    let mut changes = changes_of(record);
    changes.push(change);
    let extra = changes.len().saturating_sub(MAX_LEAD_CHANGES);
    changes.drain(..extra);
    record.lead_changes = serde_json::to_string(&changes).unwrap_or_else(|_| "[]".to_owned());
}

/// What the team calls account `id` in its 監工 role, if it is there.
pub(super) fn member_name(team: &Team, id: InstanceId) -> Option<String> {
    team.roles
        .iter()
        .find(|role| role.id == cm_proto::LEAD_ROLE)?
        .members
        .iter()
        .find(|member| member.worker == TeamMemberRef::Account(id))
        .map(|member| member.name.clone())
}

pub(super) fn named(id: InstanceId, name: String) -> TeamMemberName {
    TeamMemberName {
        worker: TeamMemberRef::Account(id),
        name,
    }
}

/// The goal as clients see it; `lead_name` names the lead of the record.
pub(super) fn view(record: &TeamGoalRecord, shown: &Shown, lead_name: Option<String>) -> TeamGoal {
    let state = state_of(&record.state);
    TeamGoal {
        id: record.id.clone(),
        team: record.team.clone(),
        title: record.title.clone(),
        session: record.session.clone(),
        folder: Some(record.folder.clone()),
        lead: record
            .lead
            .map(|id| named(id, lead_name.unwrap_or_default())),
        chat: match state {
            TeamGoalState::Starting | TeamGoalState::Running => shown.chat.clone(),
            TeamGoalState::Idle | TeamGoalState::WaitingLead => None,
        },
        host: match state {
            TeamGoalState::Starting | TeamGoalState::Running => shown.host.clone(),
            TeamGoalState::Idle | TeamGoalState::WaitingLead => None,
        },
        menu_since: shown.menu_since.filter(|_| state == TeamGoalState::Running),
        state,
        waiting: (state == TeamGoalState::WaitingLead)
            .then(|| shown.waiting.clone())
            .flatten(),
        lead_changes: changes_of(record),
        is_archived: record.is_archived,
        created_at: record.created_at,
        updated_at: record.updated_at,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn record() -> TeamGoalRecord {
        TeamGoalRecord {
            id: "oabc12".into(),
            team: "gabc12".into(),
            title: "Fix login".into(),
            folder: "/p".into(),
            session: None,
            lead: None,
            state: "idle".into(),
            is_archived: false,
            lead_changes: "[]".into(),
            created_at: Timestamp::UNIX_EPOCH,
            updated_at: Timestamp::UNIX_EPOCH,
        }
    }

    #[test]
    fn a_title_is_the_first_line_that_says_something() {
        assert_eq!(
            title_of("\n  \n  Fix the login page \nand more"),
            "Fix the login page"
        );
        assert_eq!(
            title_of(&"x".repeat(500)).chars().count(),
            MAX_GOAL_TITLE_CHARS
        );
        assert!(checked_title(" \t").is_err());
        assert!(checked_title("a\u{7}b").is_err());
        assert_eq!(checked_title(" New ").unwrap(), "New");
        assert!(checked_text("  ").is_err());
        assert!(checked_text(&"a".repeat(MAX_GOAL_TEXT_BYTES + 1)).is_err());
    }

    #[test]
    fn keeps_the_latest_lead_changes() {
        let mut goal = record();
        let id = InstanceId::generate();
        for _ in 0..MAX_LEAD_CHANGES + 3 {
            add_change(
                &mut goal,
                TeamLeadChange {
                    from: None,
                    to: named(id, "Work".into()),
                    cause: None,
                    context_lost: false,
                    at: Timestamp::UNIX_EPOCH,
                },
            );
        }
        assert_eq!(changes_of(&goal).len(), MAX_LEAD_CHANGES);
    }

    #[test]
    fn only_a_goal_being_run_says_where_to_watch_it() {
        let mut goal = record();
        let shown = Shown {
            chat: Some(ChatRef {
                instance: cm_proto::chat::InstanceId::from(uuid::Uuid::nil()),
                session: "s".into(),
            }),
            host: Some("h1".into()),
            menu_since: Some(Timestamp::UNIX_EPOCH),
            waiting: Some(TeamGoalWaiting {
                worker: None,
                until: None,
                reason: "nobody".into(),
                cause: None,
            }),
        };
        let idle = view(&goal, &shown, None);
        assert!(idle.chat.is_none() && idle.host.is_none() && idle.menu_since.is_none());
        goal.state = "starting".into();
        let starting = view(&goal, &shown, None);
        assert_eq!(starting.host.as_deref(), Some("h1"));
        assert!(
            starting.menu_since.is_none(),
            "only a running one is held by a menu"
        );
        goal.state = "running".into();
        let running = view(&goal, &shown, None);
        assert!(running.chat.is_some() && running.waiting.is_none());
        assert_eq!(
            (running.host.as_deref(), running.menu_since),
            (Some("h1"), Some(Timestamp::UNIX_EPOCH))
        );
        goal.state = "waiting_lead".into();
        let waiting = view(&goal, &shown, None);
        assert!(waiting.chat.is_none() && waiting.waiting.is_some());
        assert!(waiting.host.is_none() && waiting.menu_since.is_none());
    }
}
