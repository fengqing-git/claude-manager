//! Whose sign-in a member works with (`docs/engines.md`): limits and troubles are each sign-in's
//! own, and what only a person can mend is theirs, said once.

use cm_model::ClaudeEngineSetting;
use cm_proto::{
    ClaudeEngine, ClaudeEngineStanding, ClaudeEngineState, ClaudeEngines, CrewGoalState,
    CrewGoalWaitReason, CrewGoalWaiting, CrewNext, CrewProblem, CrewTask, CrewTaskState,
    CrewWaitReason, CrewWorker, CrewWorkerState, NewCrewMember, TeamMemberRef, UpdateCrewMember,
};
use pretty_assertions::assert_eq;
use serde_json::json;

use super::{Fixture, card, fixture};
use crate::crew::engine::{End, Output};

fn engines(desktop: ClaudeEngineStanding) -> ClaudeEngines {
    let state = |state, email: &str| ClaudeEngineState {
        state,
        email: Some(email.to_owned()),
        authorized_as: None,
        organization: None,
        sign_in_kind: None,
    };
    ClaudeEngines {
        cli: state(ClaudeEngineStanding::Ready, "cli@example.com"),
        desktop: state(desktop, "desk@example.com"),
        auto: Some(ClaudeEngine::Cli),
        is_one_sign_in: false,
        second_email: None,
        desktop_sign_in: None,
        terminal_sign_in: None,
        api_key: None,
    }
}

impl Fixture {
    /// Front's account has both sign-ins; `desktop` is how the second stands.
    pub(super) fn has_both(&self, desktop: ClaudeEngineStanding) {
        self.linux
            .engines
            .lock()
            .unwrap()
            .insert(self.other, (ClaudeEngineSetting::Auto, engines(desktop)));
    }

    pub(super) async fn front_works_with(&self, engine: Option<ClaudeEngine>) {
        let front = {
            let project = self.crew.project(&self.project).unwrap();
            project.member_named("Front").unwrap().clone()
        };
        self.crew
            .update_member(UpdateCrewMember {
                project: self.project.clone(),
                id: front.id.clone(),
                member: NewCrewMember {
                    engine,
                    ..card("Front", front.worker.clone(), 4)
                },
            })
            .await
            .unwrap();
    }

    pub(super) async fn front_worker(&self) -> CrewWorker {
        let worker = TeamMemberRef::Account(self.other);
        let workers = self.crew.workers().await.unwrap();
        workers
            .into_iter()
            .find(|shown| shown.worker == worker)
            .unwrap()
    }
}

#[tokio::test(start_paused = true)]
async fn a_limit_of_one_sign_in_does_not_rest_the_other() {
    let fixture = fixture().await;
    fixture.has_both(ClaudeEngineStanding::Ready);
    fixture.front_works_with(Some(ClaudeEngine::Desktop)).await;
    let (task, run) = fixture.playing("Front").await;
    assert_eq!(run.spec.engine, Some(ClaudeEngine::Desktop));
    run.end(End::Limit {
        until: None,
        detail: "limit reached".into(),
    });
    fixture.until(&task, CrewTaskState::Waiting).await;
    let shown = fixture.front_worker().await;
    assert_eq!(shown.state, CrewWorkerState::Ready, "Claude Code's own");
    assert_eq!(shown.desktop.unwrap().state, CrewWorkerState::Resting);
    let members = fixture.lead("members", json!({})).await.unwrap();
    let front = members["members"]
        .as_array()
        .unwrap()
        .iter()
        .find(|member| member["name"] == "Front")
        .unwrap()
        .clone();
    assert_eq!(front["state"], "resting", "{front}");

    // The same card with the other sign-in works on.
    fixture.front_works_with(Some(ClaudeEngine::Cli)).await;
    let run = fixture.engines.next().await;
    assert_eq!(run.spec.task, task);
    assert_eq!(run.spec.engine, Some(ClaudeEngine::Cli));
}

/// Each sign-in's Claude Code has its own list, which says what an alias stands for.
#[tokio::test(start_paused = true)]
async fn a_tasks_model_is_named_by_the_engine_its_card_names() {
    let fixture = fixture().await;
    let (task, _run) = fixture.playing("Front").await;
    let task = fixture.view(&task).await;
    assert_eq!(fixture.crew.engine_of_card(&task), None, "its account's");
    fixture.front_works_with(Some(ClaudeEngine::Desktop)).await;
    let engine = fixture.crew.engine_of_card(&task);
    assert_eq!(engine, Some(ClaudeEngine::Desktop));
    let gone = CrewTask {
        member: None,
        ..task
    };
    assert_eq!(fixture.crew.engine_of_card(&gone), None);
}

#[tokio::test(start_paused = true)]
async fn an_authorization_is_the_persons_and_the_task_goes_on_by_itself_after_it() {
    let fixture = fixture().await;
    fixture.has_both(ClaudeEngineStanding::NeedsAuthorization);
    fixture.front_works_with(Some(ClaudeEngine::Desktop)).await;
    let (task, run) = fixture.playing("Front").await;
    run.end(End::Unavailable {
        problem: CrewProblem::NeedsAuthorization,
        detail: "authorize it".into(),
    });
    let view = fixture
        .until_that(&task, |view| view.next == CrewNext::You)
        .await;
    assert_eq!(view.state, CrewTaskState::Waiting);
    assert_eq!(view.wait.unwrap().reason, CrewWaitReason::Resting);
    let goal = fixture.crew.goal_view(&fixture.goal).unwrap();
    assert_eq!(goal.counts.needs_you, 1);
    let shown = fixture.front_worker().await;
    assert_eq!(shown.problem, None);
    let second = shown.desktop.unwrap();
    assert_eq!(second.state, CrewWorkerState::Unavailable);
    assert_eq!(second.problem, Some(CrewProblem::NeedsAuthorization));
    assert!(fixture.read_news().await.contains("authorize it"));
    let another = fixture.start("Front").await;
    fixture
        .until_that(&another, |view| view.next == CrewNext::You)
        .await;
    assert_eq!(fixture.news(), "", "once");

    fixture.crew.check_workers_now().await;
    fixture.has_both(ClaudeEngineStanding::Ready);
    fixture.crew.check_workers_now().await;
    fixture.crew.pass().await;
    let run = fixture.engines.next().await;
    assert!([&task, &another].contains(&&run.spec.task));
}

#[tokio::test(start_paused = true)]
async fn an_account_nobody_is_signed_in_to_is_shown_so_and_one_never_read_is_not() {
    let fixture = fixture().await;
    let shown = fixture.front_worker().await;
    assert_eq!((shown.state, shown.problem), (CrewWorkerState::Ready, None));
    assert_eq!(shown.desktop, None, "never read");
    let mut nobody = engines(ClaudeEngineStanding::SignedOut);
    nobody.cli.state = ClaudeEngineStanding::SignedOut;
    nobody.auto = None;
    fixture
        .linux
        .engines
        .lock()
        .unwrap()
        .insert(fixture.other, (ClaudeEngineSetting::Auto, nobody));
    let shown = fixture.front_worker().await;
    assert_eq!(
        (shown.state, shown.problem),
        (CrewWorkerState::Unavailable, Some(CrewProblem::SignedOut))
    );
    assert_eq!(shown.desktop, None);
    fixture.has_both(ClaudeEngineStanding::Ready);
    assert_eq!(fixture.front_worker().await.state, CrewWorkerState::Ready);
}

#[tokio::test(start_paused = true)]
async fn a_run_under_way_keeps_the_sign_in_it_started_with() {
    let fixture = fixture().await;
    fixture.has_both(ClaudeEngineStanding::Ready);
    fixture.front_works_with(Some(ClaudeEngine::Desktop)).await;
    let (task, run) = fixture.playing("Front").await;
    fixture.front_works_with(None).await;
    run.say(Output::Quota(Vec::new())).await;
    run.end(End::Limit {
        until: None,
        detail: "limit reached".into(),
    });
    fixture
        .until_that(&task, |view| {
            view.state == CrewTaskState::Waiting || view.state == CrewTaskState::Working
        })
        .await;
    tokio::time::sleep(std::time::Duration::from_secs(1)).await;
    let shown = fixture.front_worker().await;
    assert_eq!(shown.desktop.unwrap().state, CrewWorkerState::Resting);
    assert_ne!(shown.state, CrewWorkerState::Resting);
}

#[tokio::test(start_paused = true)]
async fn a_task_goes_on_with_the_sign_in_it_ran_with_and_waits_for_it() {
    let fixture = fixture().await;
    fixture.has_both(ClaudeEngineStanding::Ready);
    let (task, run) = fixture.playing("Front").await;
    assert_eq!(run.spec.engine, None, "the account's");
    // Nobody is signed in to Claude Code any more: 自動 is now Claude Desktop's account.
    let alone = ClaudeEngines {
        cli: ClaudeEngineState {
            state: ClaudeEngineStanding::SignedOut,
            email: None,
            authorized_as: None,
            organization: None,
            sign_in_kind: None,
        },
        auto: Some(ClaudeEngine::Desktop),
        ..engines(ClaudeEngineStanding::Ready)
    };
    fixture
        .linux
        .engines
        .lock()
        .unwrap()
        .insert(fixture.other, (ClaudeEngineSetting::Auto, alone));
    run.end(End::Unavailable {
        problem: CrewProblem::SignedOut,
        detail: "signed out".into(),
    });
    fixture
        .until_that(&task, |view| view.next == CrewNext::You)
        .await;
    fixture.crew.check_workers_now().await;
    fixture.crew.pass().await;
    let view = fixture
        .until_that(&task, |view| view.state == CrewTaskState::Waiting)
        .await;
    assert_eq!(view.next, CrewNext::You, "not moved to the other sign-in");

    // It is signed in again: on with it.
    fixture.has_both(ClaudeEngineStanding::Ready);
    fixture.crew.check_workers_now().await;
    fixture.crew.pass().await;
    let run = fixture.engines.next().await;
    assert_eq!(run.spec.task, task);
    assert_eq!(run.spec.engine, Some(ClaudeEngine::Cli));
}

#[tokio::test(start_paused = true)]
async fn an_account_signed_in_to_claude_desktop_alone_is_shown_as_that() {
    let fixture = fixture().await;
    let alone = ClaudeEngines {
        cli: ClaudeEngineState {
            state: ClaudeEngineStanding::SignedOut,
            email: None,
            authorized_as: None,
            organization: None,
            sign_in_kind: None,
        },
        auto: Some(ClaudeEngine::Desktop),
        ..engines(ClaudeEngineStanding::Ready)
    };
    fixture
        .linux
        .engines
        .lock()
        .unwrap()
        .insert(fixture.other, (ClaudeEngineSetting::Auto, alone));
    let (task, run) = fixture.playing("Front").await;
    run.end(End::Limit {
        until: None,
        detail: "limit reached".into(),
    });
    fixture.until(&task, CrewTaskState::Waiting).await;
    let shown = fixture.front_worker().await;
    assert_eq!(shown.state, CrewWorkerState::Resting);
    assert_eq!(shown.desktop, None);
}

#[tokio::test(start_paused = true)]
async fn a_goal_that_waits_for_an_authorization_needs_the_person() {
    let fixture = fixture().await;
    {
        let mut state = fixture.crew.state();
        let goal = state.goals.get_mut(&fixture.goal).unwrap();
        goal.state = CrewGoalState::Waiting;
        goal.waiting = Some(CrewGoalWaiting {
            reason: CrewGoalWaitReason::NeedsAuthorization,
            worker: None,
            until: None,
            detail: None,
            why: None,
            short: None,
            wider: None,
        });
    }
    let needs = || {
        fixture
            .crew
            .goal_view(&fixture.goal)
            .unwrap()
            .counts
            .needs_you
    };
    assert_eq!(needs(), 1);
    fixture
        .crew
        .state()
        .goals
        .get_mut(&fixture.goal)
        .unwrap()
        .state = CrewGoalState::Idle;
    assert_eq!(needs(), 0);
}

#[tokio::test(start_paused = true)]
async fn a_lineup_keeps_the_sign_in_the_person_chose_and_an_agent_has_none() {
    let fixture = fixture().await;
    fixture.front_works_with(Some(ClaudeEngine::Desktop)).await;
    fixture.restart_keeps_engine().await;
    let error = fixture
        .crew
        .add_member(cm_proto::AddCrewMember {
            project: fixture.project.clone(),
            member: NewCrewMember {
                engine: Some(ClaudeEngine::Cli),
                ..card("Other", TeamMemberRef::Agent("a0001".into()), 1)
            },
        })
        .await
        .unwrap_err();
    assert_eq!(error.param("reason"), Some("engine_account"));
}

impl Fixture {
    async fn restart_keeps_engine(&self) {
        let saved = self
            .store
            .call(|store| store.crew_projects())
            .await
            .unwrap();
        let front = saved
            .iter()
            .flat_map(|project| &project.members)
            .find(|member| member.name == "Front")
            .unwrap();
        assert_eq!(front.engine.as_deref(), Some("desktop"));
    }
}
