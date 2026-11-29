use pretty_assertions::assert_eq;
use serde_json::json;

use super::*;
use crate::teams_goals::{TeamActivity, TeamActivityWhat};
use crate::teams_work::TeamJobPlace;

const WORK: &str = "0192f7a0-0001-7000-8000-000000000001";

fn work() -> InstanceId {
    WORK.parse().expect("an account id")
}

#[test]
fn members_are_an_account_or_an_agent_on_the_wire() {
    let account = TeamMemberRef::Account(work());
    assert_eq!(
        serde_json::to_value(&account).unwrap(),
        json!({"account": WORK})
    );
    let agent: TeamMemberRef = serde_json::from_value(json!({"agent": "a1cx"})).unwrap();
    assert_eq!(agent, TeamMemberRef::Agent("a1cx".into()));
    assert_eq!(account.key(), format!("account:{WORK}"));
    assert_eq!(agent.key(), "agent:a1cx");
    assert!(serde_json::from_value::<TeamMemberRef>(json!({"helper": WORK})).is_err());
}

#[test]
fn ids_have_their_own_letters_and_role_ids_take_presets() {
    assert!(is_team_id("g7k2ab"));
    assert!(!is_team_id("G7k2ab"));
    assert!(!is_team_id("g7k2a"));
    assert!(!is_team_id("g../ab"));
    assert!(is_goal_id("o1abcd"));
    assert!(!is_goal_id("g1abcd"));
    assert!(is_role_id("coding"));
    assert!(is_role_id(LEAD_ROLE));
    assert!(is_role_id("r9x8w7"));
    assert!(!is_role_id("r9x8w"));
    assert!(!is_role_id("../lead"));
    for preset in TeamRolePreset::ALL {
        assert_eq!(TeamRolePreset::from_id(preset.id()), Some(preset));
        let wire = serde_json::to_value(preset).unwrap();
        assert_eq!(wire, json!(preset.id()), "a preset's id is its wire name");
    }
}

#[test]
fn avatars_are_tagged_by_kind_and_strict() {
    let icon = TeamRoleAvatar::Icon {
        icon: TeamRoleIcon::Code,
        color: TeamColor::Blue,
    };
    assert_eq!(
        serde_json::to_value(&icon).unwrap(),
        json!({"kind": "icon", "icon": "code", "color": "blue"})
    );
    let text: TeamRoleAvatar =
        serde_json::from_value(json!({"kind": "text", "text": "監", "color": "amber"})).unwrap();
    assert_eq!(
        text,
        TeamRoleAvatar::Text {
            text: "監".into(),
            color: TeamColor::Amber
        }
    );
    let extra = json!({"kind": "image", "version": "0123456789abcdef", "path": "/etc"});
    assert!(serde_json::from_value::<TeamRoleAvatar>(extra).is_err());
}

#[test]
fn a_team_round_trips_with_its_roles_and_assignments() {
    let team = Team {
        id: "g7k2ab".into(),
        name: None,
        from_account: Some(work()),
        folders: vec!["/Users/me/app".into()],
        rules: TeamRules::default(),
        factory_running: true,
        roles: vec![TeamRole {
            id: "coding".into(),
            preset: Some(TeamRolePreset::Coding),
            name: None,
            duty: None,
            avatar: TeamRoleAvatar::Icon {
                icon: TeamRoleIcon::Code,
                color: TeamColor::Blue,
            },
            model: Some("opus".into()),
            effort: Some("high".into()),
            rules: TeamRoleRules {
                five_hour_switches: Some(true),
                failures_switch: None,
            },
            kinds: TeamRolePreset::Coding.default_kinds().to_vec(),
            has_own_kinds: false,
            members: vec![
                TeamMember {
                    worker: TeamMemberRef::Account(work()),
                    name: "Work".into(),
                    concurrency: 3,
                    running: 1,
                    model: None,
                    effort: None,
                },
                TeamMember {
                    worker: TeamMemberRef::Agent("a1cx".into()),
                    name: "Codex".into(),
                    concurrency: 1,
                    running: 0,
                    model: Some("gpt-a".into()),
                    effort: Some("low".into()),
                },
            ],
        }],
        dispatch: crate::TeamDispatchPolicy::default(),
        created_at: jiff::Timestamp::from_second(1_800_000_000).unwrap(),
        updated_at: jiff::Timestamp::from_second(1_800_000_100).unwrap(),
    };
    let wire = serde_json::to_value(&team).unwrap();
    assert_eq!(wire["fromAccount"], WORK);
    assert_eq!(wire["rules"]["failuresBeforeSwitch"], 3);
    assert_eq!(wire["roles"][0]["rules"], json!({"fiveHourSwitches": true}));
    assert_eq!(
        wire["roles"][0]["members"][0],
        json!({"worker": {"account": WORK}, "name": "Work", "concurrency": 3, "running": 1}),
        "an assignment that follows its role names no model"
    );
    assert_eq!(wire["roles"][0]["members"][1]["model"], "gpt-a");
    assert_eq!(wire["roles"][0]["members"][1]["effort"], "low");
    assert!(wire.get("name").is_none());
    assert_eq!(serde_json::from_value::<Team>(wire).unwrap(), team);
}

#[test]
fn requests_refuse_fields_they_do_not_know() {
    let members = json!({
        "team": "g7k2ab",
        "role": "coding",
        "members": [{"worker": {"agent": "a1cx"}, "concurrency": 2}],
    });
    let parsed: SetTeamMembers = serde_json::from_value(members.clone()).unwrap();
    assert_eq!(parsed.members[0].concurrency, 2);
    assert_eq!(
        (
            parsed.members[0].model.as_deref(),
            parsed.members[0].effort.as_deref()
        ),
        (None, None),
        "an older app's members follow their role"
    );
    let mut chosen = members.clone();
    chosen["members"][0]["model"] = json!("gpt-a");
    chosen["members"][0]["effort"] = json!("low");
    let parsed: SetTeamMembers = serde_json::from_value(chosen).unwrap();
    assert_eq!(parsed.members[0].model.as_deref(), Some("gpt-a"));
    assert_eq!(parsed.members[0].effort.as_deref(), Some("low"));
    let mut extra = members;
    extra["members"][0]["order"] = json!(1);
    assert!(serde_json::from_value::<SetTeamMembers>(extra).is_err());
    let new: NewTeam = serde_json::from_value(json!({"name": "App"})).unwrap();
    assert!(
        new.with_presets,
        "a new team gets the preset roles unless asked not to"
    );
    assert!(
        serde_json::from_value::<SetTeamMemory>(json!({"team": "g7k2ab", "text": ""})).is_err(),
        "an edit names the revision it edits"
    );
}

#[test]
fn a_role_picture_stays_out_of_debug_output() {
    let image = SetTeamRoleImage {
        team: "g7k2ab".into(),
        role: "coding".into(),
        image: "c2VjcmV0LXBpY3R1cmU=".into(),
        crop: None,
    };
    assert!(!format!("{image:?}").contains("c2VjcmV0"));
    let fetched = TeamRoleImage {
        version: "0123456789abcdef".into(),
        data_url: "data:image/png;base64,c2VjcmV0".into(),
    };
    assert!(!format!("{fetched:?}").contains("c2VjcmV0"));
}

#[test]
fn activity_says_what_happened_by_kind() {
    let entry = TeamActivity {
        seq: 7,
        at: jiff::Timestamp::from_second(1_800_000_000).unwrap(),
        role: Some("coding".into()),
        job: Some("t7k2a".into()),
        goal: None,
        worker: Some(TeamMemberName {
            worker: TeamMemberRef::Agent("a1cx".into()),
            name: "Codex".into(),
        }),
        what: TeamActivityWhat::HandedOver {
            from: TeamMemberName {
                worker: TeamMemberRef::Account(work()),
                name: "Client A".into(),
            },
            cause: Some(crate::TeamHandoverCause::WeeklyLimit),
            context_kept: false,
        },
    };
    let wire = serde_json::to_value(&entry).unwrap();
    assert_eq!(wire["what"]["kind"], "handedOver");
    assert_eq!(wire["what"]["cause"], "weekly_limit");
    assert_eq!(wire["what"]["contextKept"], false);
    assert_eq!(serde_json::from_value::<TeamActivity>(wire).unwrap(), entry);
}

#[test]
fn an_old_task_reads_without_a_place() {
    let place = TeamJobPlace {
        team: "g7k2ab".into(),
        role: None,
        goal: None,
        progress: None,
        handovers: 0,
        is_legacy: true,
        work: None,
        placement: None,
        flow: crate::TeamJobFlow::default(),
    };
    assert_eq!(
        serde_json::to_value(&place).unwrap(),
        json!({"team": "g7k2ab", "isLegacy": true})
    );
}
