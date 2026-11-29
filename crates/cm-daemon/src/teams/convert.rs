//! Between the store's records and the protocol's teams.

use cm_proto::{
    CostPreference, CrossReview, Team, TeamColor, TeamDispatchPolicy, TeamJobPlace, TeamMember,
    TeamMemberRef, TeamMemory, TeamMemoryAuthor, TeamRole, TeamRoleAvatar, TeamRoleIcon,
    TeamRolePreset, TeamRoleRules, TeamRules, WorkKind,
};
use cm_store::{
    TeamDispatchRecord, TeamJobRecord, TeamMemoryRecord, TeamRecord, TeamRoleRecord,
    TeamWorkerRecord,
};
use serde::Serialize;
use serde::de::DeserializeOwned;

/// What runs now in one assignment; 0 for any it does not name.
pub(crate) trait Load {
    fn running(&self, team: &str, role: &str, worker: &TeamMemberRef) -> u32;
}

/// Nothing runs.
#[allow(
    dead_code,
    reason = "read by the scheduler and 監工, parts B and C of docs/role-teams.md"
)]
pub(crate) struct Idle;

impl Load for Idle {
    fn running(&self, _team: &str, _role: &str, _worker: &TeamMemberRef) -> u32 {
        0
    }
}

pub(crate) fn team_view(record: &TeamRecord, load: &dyn Load) -> Team {
    Team {
        id: record.id.clone(),
        name: record.name.clone(),
        from_account: record.from_account,
        folders: record.folders.clone(),
        rules: TeamRules {
            five_hour_switches: record.five_hour_switches,
            failures_switch: record.failures_switch,
            failures_before_switch: record.failures_before_switch,
        },
        factory_running: record.factory_running,
        roles: record
            .roles
            .iter()
            .map(|role| role_view(&record.id, role, load))
            .collect(),
        dispatch: dispatch_view(&record.dispatch),
        created_at: record.created_at,
        updated_at: record.updated_at,
    }
}

fn role_view(team: &str, record: &TeamRoleRecord, load: &dyn Load) -> TeamRole {
    let preset = record.preset.as_deref().and_then(TeamRolePreset::from_id);
    let (kinds, has_own_kinds) = kinds_view(record.kinds.as_deref(), preset);
    TeamRole {
        id: record.id.clone(),
        preset,
        name: record.name.clone(),
        duty: record.duty.clone(),
        avatar: avatar_of(&record.avatar, preset),
        model: record.model.clone(),
        effort: record.effort.clone(),
        rules: TeamRoleRules {
            five_hour_switches: record.five_hour_switches,
            failures_switch: record.failures_switch,
        },
        kinds,
        has_own_kinds,
        members: record
            .members
            .iter()
            .map(|member| {
                let worker = member_ref(&member.worker);
                TeamMember {
                    running: load.running(team, &record.id, &worker),
                    worker,
                    name: member.name.clone(),
                    concurrency: member.concurrency,
                    model: member.model.clone(),
                    effort: member.effort.clone(),
                }
            })
            .collect(),
    }
}

/// The kinds a role covers: its own when stored (words this daemon does not know are left
/// out), else its preset's; and whether they are its own.
pub(crate) fn kinds_view(
    stored: Option<&[String]>,
    preset: Option<TeamRolePreset>,
) -> (Vec<WorkKind>, bool) {
    match stored {
        Some(words) => (
            words.iter().filter_map(|word| from_word(word)).collect(),
            true,
        ),
        None => (
            preset.map_or_else(Vec::new, |preset| preset.default_kinds().to_vec()),
            false,
        ),
    }
}

/// What the store keeps for a role's kinds: `None` for the preset's own.
pub(crate) fn stored_kinds(kinds: Option<&[WorkKind]>) -> Option<Vec<String>> {
    kinds.map(|kinds| kinds.iter().map(word).collect())
}

/// A team's dispatch policy; a word this daemon did not write reads as the default.
pub(crate) fn dispatch_view(record: &TeamDispatchRecord) -> TeamDispatchPolicy {
    TeamDispatchPolicy {
        cost: from_word::<CostPreference>(&record.cost).unwrap_or_default(),
        allow_borrowing: record.allow_borrowing,
        cross_review: from_word::<CrossReview>(&record.cross_review).unwrap_or_default(),
        lead_does_small: record.lead_does_small,
        lead_max_minutes: record.lead_max_minutes,
        max_running: record.max_running,
        daily_run_hours: record.daily_run_hours,
        goal_max_tasks: record.goal_max_tasks,
    }
}

pub(crate) fn stored_dispatch(policy: &TeamDispatchPolicy) -> TeamDispatchRecord {
    TeamDispatchRecord {
        cost: word(&policy.cost),
        allow_borrowing: policy.allow_borrowing,
        cross_review: word(&policy.cross_review),
        lead_does_small: policy.lead_does_small,
        lead_max_minutes: policy.lead_max_minutes,
        max_running: policy.max_running,
        daily_run_hours: policy.daily_run_hours,
        goal_max_tasks: policy.goal_max_tasks,
    }
}

/// The wire word of a plain enum (`balanced`, `ui_design`).
pub(crate) fn word(value: &impl Serialize) -> String {
    match serde_json::to_value(value) {
        Ok(serde_json::Value::String(word)) => word,
        // Only plain enums come here; they always serialize to a string.
        _ => String::new(),
    }
}

pub(crate) fn from_word<T: DeserializeOwned>(word: &str) -> Option<T> {
    serde_json::from_value(serde_json::Value::String(word.to_owned())).ok()
}

/// The stored avatar; one this daemon did not write reads as the preset's, or a plain icon.
pub(crate) fn avatar_of(stored: &str, preset: Option<TeamRolePreset>) -> TeamRoleAvatar {
    serde_json::from_str(stored).unwrap_or_else(|_| {
        preset.map_or(
            TeamRoleAvatar::Icon {
                icon: TeamRoleIcon::Code,
                color: TeamColor::Slate,
            },
            TeamRolePreset::default_avatar,
        )
    })
}

pub(crate) fn stored_avatar(avatar: &TeamRoleAvatar) -> String {
    // Plain enums and strings: serializing cannot fail.
    serde_json::to_string(avatar).unwrap_or_default()
}

pub(crate) fn member_ref(worker: &TeamWorkerRecord) -> TeamMemberRef {
    match worker {
        TeamWorkerRecord::Account(id) => TeamMemberRef::Account(*id),
        TeamWorkerRecord::Agent(id) => TeamMemberRef::Agent(id.clone()),
    }
}

pub(crate) fn worker_record(worker: &TeamMemberRef) -> TeamWorkerRecord {
    match worker {
        TeamMemberRef::Account(id) => TeamWorkerRecord::Account(*id),
        TeamMemberRef::Agent(id) => TeamWorkerRecord::Agent(id.clone()),
    }
}

pub(crate) fn memory_view(record: TeamMemoryRecord) -> TeamMemory {
    TeamMemory {
        team: record.team,
        text: record.text,
        revision: record.revision,
        updated_at: record.updated_at,
        updated_by: record.updated_by.as_deref().map(|author| match author {
            "lead" => TeamMemoryAuthor::Lead,
            _ => TeamMemoryAuthor::User,
        }),
    }
}

pub(crate) fn author_name(author: TeamMemoryAuthor) -> &'static str {
    match author {
        TeamMemoryAuthor::User => "user",
        TeamMemoryAuthor::Lead => "lead",
    }
}

/// Where a stored task sits in its team; its `progress` comes from its pack, not from here.
pub(crate) fn place_of(record: &TeamJobRecord) -> Option<TeamJobPlace> {
    record.team.as_ref().map(|team| TeamJobPlace {
        team: team.clone(),
        role: record.role.clone(),
        goal: record.goal.clone(),
        progress: None,
        handovers: record.handovers,
        is_legacy: record.is_legacy,
        work: None,
        placement: None,
        flow: cm_proto::TeamJobFlow::default(),
    })
}

/// The stored columns of a task's place: team, role, goal, whether it is old, handovers.
pub(crate) struct StoredPlace {
    pub(crate) team: Option<String>,
    pub(crate) role: Option<String>,
    pub(crate) goal: Option<String>,
    pub(crate) is_legacy: bool,
    pub(crate) handovers: u32,
}

pub(crate) fn stored_place(place: Option<&TeamJobPlace>) -> StoredPlace {
    StoredPlace {
        team: place.map(|place| place.team.clone()),
        role: place.and_then(|place| place.role.clone()),
        goal: place.and_then(|place| place.goal.clone()),
        is_legacy: place.is_some_and(|place| place.is_legacy),
        handovers: place.map_or(0, |place| place.handovers),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The migration gives teams made from old settings the presets' own avatars.
    #[test]
    fn the_migration_avatars_are_the_presets() {
        assert_eq!(cm_store::PRESET_AVATARS.len(), TeamRolePreset::ALL.len());
        for ((id, stored), preset) in cm_store::PRESET_AVATARS.iter().zip(TeamRolePreset::ALL) {
            assert_eq!(*id, preset.id());
            assert_eq!(*stored, stored_avatar(&preset.default_avatar()));
            assert_eq!(avatar_of(stored, None), preset.default_avatar());
        }
    }

    #[test]
    fn a_role_without_kinds_of_its_own_covers_its_presets() {
        let (kinds, is_own) = kinds_view(None, Some(TeamRolePreset::Coding));
        assert_eq!(kinds, TeamRolePreset::Coding.default_kinds());
        assert!(!is_own);
        let words = vec!["docs".to_owned(), "teleport".to_owned()];
        assert_eq!(
            kinds_view(Some(&words), Some(TeamRolePreset::Coding)),
            (vec![WorkKind::Docs], true)
        );
        assert_eq!(kinds_view(None, None), (Vec::new(), false));
        assert_eq!(
            stored_kinds(Some(&[WorkKind::UiDesign])),
            Some(vec!["ui_design".to_owned()])
        );
    }

    #[test]
    fn a_dispatch_policy_round_trips_and_unknown_words_read_as_defaults() {
        let policy = TeamDispatchPolicy {
            cost: CostPreference::Quality,
            allow_borrowing: false,
            cross_review: CrossReview::All,
            lead_does_small: false,
            lead_max_minutes: 20,
            max_running: Some(6),
            daily_run_hours: Some(8),
            goal_max_tasks: Some(60),
        };
        assert_eq!(dispatch_view(&stored_dispatch(&policy)), policy);
        assert_eq!(
            dispatch_view(&TeamDispatchRecord::default()),
            TeamDispatchPolicy::default()
        );
        let odd = TeamDispatchRecord {
            cost: "free".to_owned(),
            ..TeamDispatchRecord::default()
        };
        assert_eq!(dispatch_view(&odd).cost, CostPreference::Balanced);
    }

    #[test]
    fn an_unreadable_avatar_reads_as_the_presets() {
        assert_eq!(
            avatar_of("{", Some(TeamRolePreset::Testing)),
            TeamRolePreset::Testing.default_avatar()
        );
    }
}
