//! The model and effort a run starts on, and the check of what a person gives an assignment.

use std::path::PathBuf;

use cm_proto::{AgentModel, ErrorCode, TeamJobState, TeamMember};
use jiff::Timestamp;

use super::*;
use crate::team::board::tests::entry;
use crate::team::roles::pack::tests::{place, role_team};
use crate::team::task::Doer;
use crate::team::tests::{Fixture, fixture};

fn choice(model: Option<&str>, effort: Option<&str>) -> Choice {
    Choice {
        model: model.map(str::to_owned),
        effort: effort.map(str::to_owned),
    }
}

fn agent(kind: HostAgentKind, own: Choice) -> Runner {
    Runner::Agent {
        kind,
        own,
        carried: None,
    }
}

#[test]
fn an_account_takes_model_and_effort_each_from_the_first_that_sets_it() {
    let role = choice(Some("opus"), Some("high"));
    let assignment = choice(Some("sonnet"), None);
    let none = Choice::default();
    assert_eq!(
        resolve(&none, &assignment, &role, Runner::Account),
        choice(Some("sonnet"), Some("high")),
        "the member's model in the role, the role's effort"
    );
    let asked = choice(Some("haiku"), Some("low"));
    assert_eq!(
        resolve(&asked, &assignment, &role, Runner::Account),
        choice(Some("sonnet"), Some("low")),
        "the member's own model in the role beats the task's; the task's effort beats the role's"
    );
    assert_eq!(
        resolve(&asked, &none, &role, Runner::Account),
        asked,
        "without one, the task's own choice comes before the role's"
    );
    assert_eq!(
        resolve(&none, &none, &role, Runner::Account),
        role,
        "the role's defaults"
    );
    assert_eq!(
        resolve(&none, &none, &none, Runner::Account),
        none,
        "Claude Code's own"
    );
    assert_eq!(
        for_claude(&[&assignment, &role]),
        choice(Some("sonnet"), Some("high")),
        "監工's: its own in the role, then the role's"
    );
}

#[test]
fn an_agent_takes_model_and_effort_together_and_a_role_default_only_for_claude_code() {
    let role = choice(Some("opus"), Some("high"));
    let own = choice(Some("gpt-a"), Some("low"));
    let none = Choice::default();
    let effort_only = choice(None, Some("medium"));
    assert_eq!(
        resolve(
            &none,
            &effort_only,
            &role,
            agent(HostAgentKind::Codex, own.clone())
        ),
        effort_only,
        "its assignment's pair, the effort for its default model"
    );
    assert_eq!(
        resolve(
            &none,
            &none,
            &role,
            agent(HostAgentKind::Codex, own.clone())
        ),
        own,
        "a role's Claude Code default is not Codex's: its own"
    );
    assert_eq!(
        resolve(
            &none,
            &none,
            &role,
            agent(HostAgentKind::ClaudeCode, own.clone())
        ),
        role,
        "a Claude Code agent takes the role's"
    );
    assert_eq!(
        resolve(
            &none,
            &none,
            &role,
            agent(HostAgentKind::Gemini, none.clone())
        ),
        none,
        "Gemini CLI keeps its own setting"
    );
    let asked = choice(Some("gpt-b"), None);
    assert_eq!(
        resolve(
            &asked,
            &effort_only,
            &role,
            agent(HostAgentKind::Codex, own.clone())
        ),
        effort_only,
        "the member's own pair beats the task's"
    );
    assert_eq!(
        resolve(
            &asked,
            &none,
            &role,
            agent(HostAgentKind::Codex, own.clone())
        ),
        asked,
        "without one, the task's own choice, whole"
    );
    let carried = choice(Some("gpt-b"), Some("low"));
    let going_on = Runner::Agent {
        kind: HostAgentKind::Codex,
        own: own.clone(),
        carried: Some(carried.clone()),
    };
    assert_eq!(
        resolve(&none, &none, &role, going_on),
        carried,
        "the same agent goes on with what its task holds, a model picked after a refusal say"
    );
    let set = choice(Some("gpt-a"), Some("high"));
    let going_on = Runner::Agent {
        kind: HostAgentKind::Codex,
        own,
        carried: Some(carried),
    };
    assert_eq!(
        resolve(&none, &set, &role, going_on),
        set,
        "what the person set comes before it"
    );
}

fn codex_models() -> Vec<AgentModel> {
    let model = |id: &str, efforts: &[&str], is_default: bool| AgentModel {
        id: id.into(),
        label: id.into(),
        description: None,
        efforts: efforts.iter().map(|effort| (*effort).to_owned()).collect(),
        default_effort: None,
        is_default,
    };
    vec![
        model("gpt-a", &["low", "high"], true),
        model("gpt-b", &["low", "medium"], false),
    ]
}

#[test]
fn an_agents_choice_must_be_one_it_offers() {
    let offered = codex_models();
    let worker = TeamMemberRef::Agent("a7k2".into());
    assert!(check_offered(&offered, &worker, &choice(Some("gpt-b"), Some("medium"))).is_ok());
    assert!(
        check_offered(&offered, &worker, &choice(None, Some("high"))).is_ok(),
        "an effort its default model takes"
    );
    let unknown = check_offered(&offered, &worker, &choice(Some("gpt-z"), None)).unwrap_err();
    assert_eq!(unknown.code, ErrorCode::InvalidRequest);
    assert_eq!(
        (unknown.param("field"), unknown.param("reason")),
        (Some("model"), Some("unknown_model"))
    );
    assert_eq!(unknown.param("worker"), Some("agent:a7k2"));
    assert!(
        unknown.message.contains("gpt-a, gpt-b"),
        "{}",
        unknown.message
    );
    let effort =
        check_offered(&offered, &worker, &choice(Some("gpt-a"), Some("medium"))).unwrap_err();
    assert_eq!(
        (effort.param("field"), effort.param("reason")),
        (Some("effort"), Some("unknown_effort"))
    );
}

#[tokio::test]
async fn an_account_takes_the_apps_claude_code_models_and_its_own_list() {
    let fixture = fixture().await;
    let lucky = TeamMemberRef::Account(fixture.helper);
    let team = &fixture.team;
    for model in CLAUDE_MODELS {
        team.check_member_choice(&lucky, &choice(Some(model), Some("xhigh")))
            .await
            .unwrap();
    }
    let unknown = team
        .check_member_choice(&lucky, &choice(Some("sonnet[1m]"), None))
        .await
        .unwrap_err();
    assert_eq!(
        (unknown.param("field"), unknown.param("reason")),
        (Some("model"), Some("unknown_model"))
    );
    assert!(
        unknown.message.contains("claude-opus-4-8"),
        "{}",
        unknown.message
    );
    let effort = team
        .check_member_choice(&lucky, &choice(None, Some("turbo")))
        .await
        .unwrap_err();
    assert_eq!(
        (effort.param("field"), effort.param("reason")),
        (Some("effort"), Some("unknown_effort"))
    );
    assert!(effort.message.contains("low, medium, high, xhigh, max"));

    // What its own Claude Code listed counts too, but `default` is no model to name.
    let mut listed = codex_models();
    listed[0].id = "default".into();
    listed[1].id = "sonnet[1m]".into();
    let text = serde_json::to_string(&listed).unwrap();
    let helper = fixture.helper;
    fixture
        .store
        .call(move |store| store.set_account_models(helper, &text, Timestamp::now()))
        .await
        .unwrap();
    team.check_member_choice(&lucky, &choice(Some("sonnet[1m]"), None))
        .await
        .unwrap();
    assert!(
        team.check_member_choice(&lucky, &choice(Some("default"), None))
            .await
            .is_err()
    );
    let other = TeamMemberRef::Account(fixture.other);
    assert!(
        team.check_member_choice(&other, &choice(Some("sonnet[1m]"), None))
            .await
            .is_err(),
        "only the account that lists it"
    );
}

fn an_agent(id: &str, kind: HostAgentKind) -> Agent {
    Agent {
        id: id.into(),
        name: id.into(),
        kind,
        cli: None,
        program: PathBuf::from("/usr/local/bin/agent"),
        args: Vec::new(),
        model: Some("gpt-a".into()),
        effort: Some("low".into()),
        concurrency: 1,
        version: None,
    }
}

async fn add_agent(fixture: &Fixture, agent: &Agent) {
    let record = agent.record(Timestamp::UNIX_EPOCH);
    fixture
        .store
        .call(move |store| store.add_host_agent(&record))
        .await
        .unwrap();
}

fn member(worker: TeamMemberRef, model: Option<&str>, effort: Option<&str>) -> TeamMember {
    TeamMember {
        worker,
        name: String::new(),
        concurrency: 1,
        running: 0,
        model: model.map(str::to_owned),
        effort: effort.map(str::to_owned),
    }
}

/// 程式設計 defaults to Opus at high; Lucky is on Sonnet there, Codex on gpt-b at medium, and a
/// Claude Code agent and Other follow the role.
#[tokio::test]
async fn a_run_starts_on_its_members_choice_in_the_role_then_the_roles() {
    let fixture = fixture().await;
    let codex = an_agent("acodex", HostAgentKind::Codex);
    let claude = an_agent("aclaud", HostAgentKind::ClaudeCode);
    add_agent(&fixture, &codex).await;
    add_agent(&fixture, &claude).await;
    let mut team = role_team();
    team.roles[1].model = Some("opus".into());
    team.roles[1].effort = Some("high".into());
    team.roles[1].members = vec![
        member(TeamMemberRef::Account(fixture.helper), Some("sonnet"), None),
        member(
            TeamMemberRef::Agent(codex.id.clone()),
            Some("gpt-b"),
            Some("medium"),
        ),
        member(TeamMemberRef::Agent(claude.id.clone()), None, None),
        member(TeamMemberRef::Account(fixture.other), None, None),
    ];
    fixture.team.put_role_team(team).await;
    let mut task = entry("t0001", fixture.main, fixture.helper, TeamJobState::Queued);
    task.job.place = Some(place(Some("coding")));
    let job = task.job;
    let none = Choice::default();
    let run = |doer: Doer, asked: Choice| {
        let (team, job) = (&fixture.team, &job);
        async move { team.run_choice(job, &doer, &asked, None).await }
    };
    assert_eq!(
        run(Doer::Account(fixture.helper), none.clone()).await,
        Some(choice(Some("sonnet"), Some("high")))
    );
    assert_eq!(
        run(Doer::Account(fixture.other), none.clone()).await,
        Some(choice(Some("opus"), Some("high")))
    );
    assert_eq!(
        run(Doer::Account(fixture.helper), choice(Some("haiku"), None)).await,
        Some(choice(Some("sonnet"), Some("high"))),
        "Lucky's own model in the role beats what the task asked for"
    );
    assert_eq!(
        run(Doer::Account(fixture.other), choice(Some("haiku"), None)).await,
        Some(choice(Some("haiku"), Some("high"))),
        "Other has none: what the task asked for, before the role's"
    );
    assert_eq!(
        run(Doer::Agent(codex.clone()), none.clone()).await,
        Some(choice(Some("gpt-b"), Some("medium")))
    );
    assert_eq!(
        run(Doer::Agent(claude), none.clone()).await,
        Some(choice(Some("opus"), Some("high")))
    );
    let mut legacy = job.clone();
    legacy.place = Some(place(None));
    assert_eq!(
        fixture
            .team
            .run_choice(&legacy, &Doer::Agent(codex), &none, None)
            .await,
        None,
        "an old task keeps what it holds"
    );
}
