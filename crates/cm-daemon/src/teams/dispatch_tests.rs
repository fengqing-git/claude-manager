//! Suggestion cards on an in-memory store (`docs/team-dispatch.md`〈建議卡〉): one card per goal
//! and action, a dismissed one staying dismissed, and applying each action through the team's
//! own change, the card left open when it cannot be done.

use std::sync::Arc;

use cm_model::{Environment, InstanceId, InstanceName, Locale, Resources, Timezone};
use cm_proto::{
    Event, TeamMemberName, TeamMemberRef, TeamRolePreset, TeamSuggestion, TeamSuggestionAction,
    TeamSuggestionState, WorkKind,
};
use cm_store::{
    HostAgentRecord, NewInstanceRecord, Store, TeamMemberRecord, TeamRecord, TeamWorkerRecord,
};
use jiff::Timestamp;

use super::*;
use crate::teams::Teams;
use crate::teams::handlers::preset_role;

const TEAM: &str = "gaaaaa";
const AGENT: &str = "a1cx";

struct Cards {
    teams: Arc<Teams>,
    store: StoreHandle,
    events: EventBus,
    lucky: InstanceId,
    _folder: tempfile::TempDir,
}

fn account(store: &mut Store, name: &str) -> InstanceId {
    let id = InstanceId::generate();
    store
        .create_instance(NewInstanceRecord {
            id,
            name: InstanceName::parse(name).unwrap(),
            color: None,
            proxy_id: None,
            environment: Environment {
                timezone: Timezone::utc(),
                locale: Locale::parse("en_US.UTF-8").unwrap(),
            },
            resources: Resources::DEFAULT,
            hardware: cm_model::HardwareProfile::default(),
            share_sessions: false,
            sync_host_sessions: false,
            claude_version: None,
            created_at: Timestamp::UNIX_EPOCH,
        })
        .unwrap();
    id
}

/// 監工 is Main; Lucky codes; 測試 has nobody; Codex is an agent in no role.
async fn cards() -> Cards {
    let mut store = Store::open_in_memory().unwrap();
    let main = account(&mut store, "Main");
    let lucky = account(&mut store, "Lucky");
    store
        .add_host_agent(&HostAgentRecord {
            id: AGENT.into(),
            name: "Codex".into(),
            kind: "codex".into(),
            cli: None,
            program: "/usr/local/bin/codex".into(),
            args: Vec::new(),
            model: None,
            effort: None,
            concurrency: 2,
            version: None,
            created_at: Timestamp::UNIX_EPOCH,
        })
        .unwrap();
    let member = |id: InstanceId| TeamMemberRecord {
        worker: TeamWorkerRecord::Account(id),
        name: String::new(),
        concurrency: 1,
        model: None,
        effort: None,
    };
    let mut lead = preset_role(TeamRolePreset::Lead);
    lead.members.push(member(main));
    let mut coding = preset_role(TeamRolePreset::Coding);
    coding.members.push(member(lucky));
    store
        .create_team(&TeamRecord {
            id: TEAM.into(),
            name: Some("Editor".into()),
            from_account: None,
            folders: Vec::new(),
            five_hour_switches: false,
            failures_switch: true,
            failures_before_switch: 3,
            factory_running: true,
            roles: vec![lead, coding, preset_role(TeamRolePreset::Testing)],
            dispatch: cm_store::TeamDispatchRecord::default(),
            created_at: Timestamp::UNIX_EPOCH,
            updated_at: Timestamp::UNIX_EPOCH,
        })
        .unwrap();
    let store = StoreHandle::new(store);
    let events = EventBus::new();
    let folder = tempfile::tempdir().unwrap();
    let teams = Teams::new(store.clone(), events.clone(), folder.path());
    teams.load().await;
    Cards {
        teams,
        store,
        events,
        lucky,
        _folder: folder,
    }
}

fn codex() -> TeamMemberName {
    TeamMemberName {
        worker: TeamMemberRef::Agent(AGENT.into()),
        name: "Codex".into(),
    }
}

impl Cards {
    async fn card(&self, jobs: &[&str], action: TeamSuggestionAction) -> TeamSuggestion {
        suggest(
            &self.store,
            &self.events,
            TEAM,
            Some("oabc12".into()),
            Some(WorkKind::Algorithm),
            jobs.iter().map(|job| (*job).to_owned()).collect(),
            action,
        )
        .await
        .unwrap()
    }

    async fn apply(&self, card: &TeamSuggestion) -> Result<TeamSuggestion, ApiError> {
        apply::applied(&self.teams, &self.store, &self.events, &card.id).await
    }

    fn role(&self, id: &str) -> Option<cm_proto::TeamRole> {
        self.teams
            .get(TEAM)
            .unwrap()
            .roles
            .into_iter()
            .find(|role| role.id == id)
    }

    async fn listed(&self) -> Vec<TeamSuggestion> {
        listed(&self.store, TEAM).await.unwrap()
    }
}

#[test]
fn kinds_are_named_once() {
    assert!(check_kinds("kinds", &[WorkKind::Docs, WorkKind::Testing]).is_ok());
    let error = check_kinds("kinds", &[WorkKind::Docs, WorkKind::Docs]).unwrap_err();
    assert_eq!(error.params["reason"], "repeated");
}

#[tokio::test]
async fn one_card_per_goal_and_action_and_a_declined_one_stays_declined() {
    let cards = cards().await;
    let add = TeamSuggestionAction::AddMember {
        role: "testing".into(),
        worker: codex(),
    };
    let first = cards.card(&["t0001"], add.clone()).await;
    let again = cards.card(&["t0002", "t0001"], add.clone()).await;
    assert_eq!(again.id, first.id);
    assert_eq!(again.jobs, ["t0001", "t0002"]);
    let other = cards
        .card(&["t0003"], TeamSuggestionAction::AllowBorrowing)
        .await;
    assert_ne!(other.id, first.id, "another action, another card");
    act_on_dismissed(&cards, &first).await;
    let later = cards.card(&["t0004"], add).await;
    assert_eq!(later.id, first.id);
    assert_eq!(
        later.state,
        TeamSuggestionState::Dismissed,
        "never asked twice"
    );
    assert_eq!(later.jobs, ["t0001", "t0002", "t0004"]);
    assert_eq!(cards.listed().await.len(), 2);
}

async fn act_on_dismissed(cards: &Cards, card: &TeamSuggestion) {
    let id = card.id.clone();
    cards
        .store
        .call(move |store| store.decide_team_suggestion(&id, "dismissed", Timestamp::now()))
        .await
        .unwrap()
        .unwrap();
}

#[tokio::test]
async fn applying_adds_the_member_then_marks_the_card_and_tells_everyone() {
    let cards = cards().await;
    let mut heard = cards.events.subscribe();
    let card = cards
        .card(
            &["t0001"],
            TeamSuggestionAction::AddMember {
                role: "testing".into(),
                worker: codex(),
            },
        )
        .await;
    let applied = cards.apply(&card).await.unwrap();
    assert_eq!(applied.state, TeamSuggestionState::Applied);
    assert!(applied.decided_at.is_some());
    let testing = cards.role("testing").unwrap();
    assert_eq!(testing.members.len(), 1);
    assert_eq!(testing.members[0].worker, codex().worker);
    assert_eq!(testing.members[0].concurrency, 1);
    let (mut changed, mut told) = (false, false);
    while let Ok(event) = heard.try_recv() {
        match event {
            Event::TeamsChanged(team) => {
                changed |= team
                    .roles
                    .iter()
                    .any(|role| role.id == "testing" && !role.members.is_empty())
            }
            Event::TeamsSuggestion(said) => {
                told |= said.id == card.id && said.state == TeamSuggestionState::Applied;
            }
            _ => {}
        }
    }
    assert!(changed && told, "teams.changed and teams.suggestion");
    let error = cards.apply(&card).await.unwrap_err();
    assert_eq!(error.code, ErrorCode::Conflict, "decided once");
    assert_eq!(error.params["reason"], "decided");
    let error = super::dismissed(&cards.store, &cards.events, &card.id)
        .await
        .unwrap_err();
    assert_eq!(
        (error.code, error.params["reason"].as_str()),
        (ErrorCode::Conflict, "decided")
    );
    assert!(
        error.message.contains("already decided"),
        "{}",
        error.message
    );
}

#[tokio::test]
async fn applying_brings_back_a_preset_role_with_its_kinds_and_member() {
    let cards = cards().await;
    assert!(cards.role("docs").is_none());
    let card = cards
        .card(
            &["t0001"],
            TeamSuggestionAction::AddRole {
                preset: TeamRolePreset::Docs,
                worker: Some(TeamMemberName {
                    worker: TeamMemberRef::Account(cards.lucky),
                    name: "Lucky".into(),
                }),
            },
        )
        .await;
    cards.apply(&card).await.unwrap();
    let docs = cards.role("docs").unwrap();
    assert_eq!(docs.preset, Some(TeamRolePreset::Docs));
    assert_eq!(docs.kinds, [WorkKind::Docs]);
    assert!(!docs.has_own_kinds);
    assert_eq!(docs.members[0].worker, TeamMemberRef::Account(cards.lucky));
    let lead = cards
        .card(
            &["t0002"],
            TeamSuggestionAction::AddRole {
                preset: TeamRolePreset::Lead,
                worker: None,
            },
        )
        .await;
    assert!(cards.apply(&lead).await.is_err());
}

#[tokio::test]
async fn applying_lets_a_role_take_a_kind_or_turns_borrowing_on() {
    let cards = cards().await;
    let kind = cards
        .card(
            &["t0001"],
            TeamSuggestionAction::AddKind {
                role: "testing".into(),
                kind: WorkKind::Review,
            },
        )
        .await;
    cards.apply(&kind).await.unwrap();
    let testing = cards.role("testing").unwrap();
    assert_eq!(testing.kinds, [WorkKind::Testing, WorkKind::Review]);
    assert!(testing.has_own_kinds);
    let policy = |cards: &Cards| cards.teams.get(TEAM).unwrap().dispatch;
    cards
        .teams
        .change(TEAM, |record| {
            record.dispatch.allow_borrowing = false;
            Ok(())
        })
        .await
        .unwrap();
    assert!(!policy(&cards).allow_borrowing);
    let borrowing = cards
        .card(&["t0002"], TeamSuggestionAction::AllowBorrowing)
        .await;
    cards.apply(&borrowing).await.unwrap();
    assert!(policy(&cards).allow_borrowing);
    let lineup = cards
        .card(
            &["t0003"],
            TeamSuggestionAction::OpenLineup {
                role: Some("testing".into()),
            },
        )
        .await;
    let before = cards.teams.get(TEAM).unwrap().roles;
    let applied = cards.apply(&lineup).await.unwrap();
    assert_eq!(applied.state, TeamSuggestionState::Applied);
    assert_eq!(cards.teams.get(TEAM).unwrap().roles, before);
}

#[tokio::test]
async fn a_card_that_cannot_be_applied_stays_open() {
    let cards = cards().await;
    let gone = cards
        .card(
            &["t0001"],
            TeamSuggestionAction::AddMember {
                role: "testing".into(),
                worker: TeamMemberName {
                    worker: TeamMemberRef::Agent("gone".into()),
                    name: "Gone".into(),
                },
            },
        )
        .await;
    let error = cards.apply(&gone).await.unwrap_err();
    assert_eq!(error.code, ErrorCode::NotFound);
    assert_eq!(error.message, "Gone is no longer on this computer");
    assert_eq!(error.params["reference"], "Gone", "its name, not its key");
    assert_eq!(error.params["reason"], "member_gone");
    assert!(!error.message.contains("agent:"), "{}", error.message);
    let no_role = cards
        .card(
            &["t0002"],
            TeamSuggestionAction::AddKind {
                role: "rzzzzz".into(),
                kind: WorkKind::Docs,
            },
        )
        .await;
    assert!(cards.apply(&no_role).await.is_err());
    let lead = cards
        .card(
            &["t0003"],
            TeamSuggestionAction::AddMember {
                role: LEAD_ROLE.into(),
                worker: codex(),
            },
        )
        .await;
    assert!(cards.apply(&lead).await.is_err());
    for card in cards.listed().await {
        assert_eq!(card.state, TeamSuggestionState::Open, "{}", card.id);
    }
    assert!(cards.role("testing").unwrap().members.is_empty());
    let unknown = apply::applied(&cards.teams, &cards.store, &cards.events, "szzzzz")
        .await
        .unwrap_err();
    assert_eq!(unknown.code, ErrorCode::NotFound);
}

#[tokio::test]
async fn applying_and_dismissing_at_once_decide_a_card_once() {
    let cards = cards().await;
    let card = cards
        .card(&["t0001"], TeamSuggestionAction::AllowBorrowing)
        .await;
    let (applied, dismissed) = tokio::join!(
        cards.apply(&card),
        super::dismissed(&cards.store, &cards.events, &card.id)
    );
    let decided: Vec<TeamSuggestionState> = [&applied, &dismissed]
        .into_iter()
        .filter_map(|done| done.as_ref().ok().map(|card| card.state))
        .collect();
    assert_eq!(decided.len(), 1, "{applied:?} {dismissed:?}");
    let refused = [applied, dismissed]
        .into_iter()
        .find_map(Result::err)
        .unwrap();
    assert_eq!(refused.code, ErrorCode::Conflict);
    assert_eq!(refused.params["reason"], "decided");
    let stored = cards
        .listed()
        .await
        .into_iter()
        .find(|found| found.id == card.id)
        .unwrap();
    assert_eq!(stored.state, decided[0]);
}

#[tokio::test]
async fn a_card_joined_by_another_kind_is_about_its_action_alone() {
    let cards = cards().await;
    let first = cards
        .card(&["t0001"], TeamSuggestionAction::AllowBorrowing)
        .await;
    assert_eq!(first.kind, Some(WorkKind::Algorithm));
    let joined = suggest(
        &cards.store,
        &cards.events,
        TEAM,
        Some("oabc12".into()),
        Some(WorkKind::Docs),
        vec!["t0002".into()],
        TeamSuggestionAction::AllowBorrowing,
    )
    .await
    .unwrap();
    assert_eq!(joined.id, first.id);
    assert_eq!(joined.kind, None);
    assert_eq!(joined.jobs, ["t0001", "t0002"]);
}
