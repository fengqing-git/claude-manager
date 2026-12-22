//! What blocks a goal's landing, set aside by the person.

use std::time::Duration;

use cm_proto::{
    ApiError, CrewGoal, CrewGoalTarget, CrewLanding, CrewLandingProblem, CrewLandingState,
    UpdateCrewProject,
};
use cm_remote::api::CrewGoalNeed;
use pretty_assertions::assert_eq;
use serde_json::{Value, json};

use super::{Fixture, fixture};
use crate::crew::actions::By;
use crate::crew::asker::{Asker, asking};
use crate::crew::git::Landed;
use crate::crew::person;
use crate::remote::crew::view::need_of;

impl Fixture {
    /// From now on landing stops at `problem`.
    fn block(&self, problem: CrewLandingProblem) {
        *self.places.landed.lock().unwrap() = Some(Landed::Blocked {
            into: "main".into(),
            problem,
            files: Vec::new(),
        });
    }

    /// 駕駛員 lands; what it is told.
    async fn lands(&self) -> Value {
        self.lead("land", json!({})).await.unwrap()
    }

    async fn dismiss(&self) -> Result<CrewGoal, ApiError> {
        let target = CrewGoalTarget {
            goal: self.goal.clone(),
        };
        asking(Asker::Person, person::dismiss_landing(&self.crew, target)).await
    }

    fn landing(&self) -> CrewLanding {
        let goal = self.crew.goal_view(&self.goal).unwrap();
        goal.landing.expect("something to land")
    }

    /// Whether the app, a phone and 駕駛員's open items each have the person act on it.
    async fn told(&self) -> [bool; 3] {
        let goal = self.crew.goal_view(&self.goal).unwrap();
        let landing = self.landing();
        let open = self.crew.open_items_text(&self.goal).await;
        [
            landing.state == CrewLandingState::Blocked && !landing.is_dismissed(),
            need_of(&goal) == Some(CrewGoalNeed::Landing),
            open.contains("landing into main is blocked"),
        ]
    }
}

/// A goal with a branch whose landing the person set aside at `problem`.
async fn set_aside(problem: CrewLandingProblem) -> (Fixture, super::Played) {
    let fixture = fixture().await;
    let (_task, run) = fixture.playing("Codex").await;
    fixture.until_branch().await;
    fixture.block(problem);
    fixture.lands().await;
    assert!(fixture.told().await[0]);
    let view = fixture.dismiss().await.unwrap();
    assert!(view.landing.unwrap().is_dismissed());
    (fixture, run)
}

#[tokio::test(start_paused = true)]
async fn what_the_person_set_aside_is_brought_up_nowhere_even_after_a_restart() {
    let (mut fixture, _run) = set_aside(CrewLandingProblem::BranchChanged).await;
    let landing = fixture.landing();
    let dismissed = landing.dismissed.unwrap();
    assert_eq!(dismissed.problem, CrewLandingProblem::BranchChanged);
    assert_eq!(dismissed.commit, Some("b".repeat(40)));
    assert_eq!(fixture.told().await, [false; 3]);
    let goal = fixture.crew.goal_view(&fixture.goal).unwrap();
    assert_eq!(goal.counts.needs_you, 0);

    fixture.restart().await;
    assert_eq!(fixture.told().await, [false; 3]);

    // 駕駛員 tries again and nothing changed: it is not sent to the person.
    let again = fixture.lands().await;
    assert_eq!(again["landing"]["problem"], "branch_changed");
    assert_eq!(again["landing"]["set_aside"], true);
    let next = again["next"].as_str().unwrap();
    assert!(next.contains("do not bring it up"), "{next}");
    assert!(next.contains("Only if they just asked"), "{next}");
    assert!(!next.contains("ask the person"), "{next}");
    assert_eq!(fixture.told().await, [false; 3]);
    let page = fixture.crew.handover_text(&fixture.goal).await;
    assert!(page.contains("the person set that aside"), "{page}");
    // Counting again without another commit changes nothing.
    fixture.crew.goal_changed(&fixture.goal).await;
    assert_eq!(fixture.told().await, [false; 3]);
}

#[tokio::test(start_paused = true)]
async fn another_commit_on_the_goals_branch_brings_it_up_again() {
    let (fixture, _run) = set_aside(CrewLandingProblem::BranchChanged).await;
    *fixture.places.ahead.lock().unwrap() = Some(2);
    *fixture.places.at.lock().unwrap() = Some("c".repeat(40));
    fixture.crew.goal_changed(&fixture.goal).await;
    let landing = fixture.landing();
    assert_eq!(
        (landing.state, landing.ahead, landing.dismissed),
        (CrewLandingState::Open, 2, None)
    );
    let told = fixture.lands().await;
    assert!(told["next"].as_str().unwrap().contains("ask the person"));
    assert_eq!(told["landing"].get("set_aside"), None);
    assert_eq!(fixture.told().await, [true; 3]);
}

#[tokio::test(start_paused = true)]
async fn a_commit_that_came_with_the_next_try_brings_it_up_again() {
    let (fixture, _run) = set_aside(CrewLandingProblem::Dirty).await;
    // Landing brought the work branch in before it stopped at the same thing.
    *fixture.places.at.lock().unwrap() = Some("c".repeat(40));
    fixture.lands().await;
    assert_eq!(fixture.told().await, [true; 3]);
}

#[tokio::test(start_paused = true)]
async fn something_else_in_the_way_brings_it_up_again_until_it_lands() {
    let (fixture, _run) = set_aside(CrewLandingProblem::BranchChanged).await;
    fixture.block(CrewLandingProblem::Conflict);
    let told = fixture.lands().await;
    assert_eq!(told["landing"]["problem"], "conflict");
    let landing = fixture.landing();
    assert_eq!(landing.problem, Some(CrewLandingProblem::Conflict));
    assert_eq!(landing.dismissed, None);
    assert!(fixture.told().await[0]);

    // Set aside too, it stays 駕駛員's to resolve.
    fixture.dismiss().await.unwrap();
    assert_eq!(fixture.told().await, [false; 3]);
    let again = fixture.lands().await;
    assert!(
        again["next"]
            .as_str()
            .unwrap()
            .contains("resolves these files")
    );

    *fixture.places.landed.lock().unwrap() = Some(Landed::Done {
        into: "main".into(),
        commit: "d".repeat(40),
    });
    fixture.lands().await;
    let landing = fixture.landing();
    assert_eq!(landing.state, CrewLandingState::Landed);
    assert_eq!((landing.problem, landing.dismissed), (None, None));
    assert_eq!(fixture.told().await, [false; 3]);
}

#[tokio::test(start_paused = true)]
async fn the_persons_own_try_says_again_what_is_in_the_way() {
    let (fixture, _run) = set_aside(CrewLandingProblem::BranchChanged).await;
    let tried = fixture
        .crew
        .land_goal_by(&fixture.goal, By::You, true)
        .await
        .unwrap();
    assert!(!tried.landing.unwrap().is_dismissed());
    assert_eq!(fixture.told().await, [true; 3]);
}

#[tokio::test(start_paused = true)]
async fn what_the_person_has_not_seen_is_never_set_aside() {
    let (fixture, _run) = set_aside(CrewLandingProblem::Dirty).await;
    fixture.crew.goal_changed(&fixture.goal).await;
    fixture.block(CrewLandingProblem::BranchChanged);
    fixture.lands().await;
    // 駕駛員 tries again and meets something else while git takes its time.
    *fixture.places.slow.lock().unwrap() = Duration::from_secs(2);
    let (dismissed, ()) = tokio::join!(fixture.dismiss(), async {
        tokio::time::sleep(Duration::from_secs(1)).await;
        fixture.block(CrewLandingProblem::Conflict);
        fixture.lands().await;
    });
    assert_eq!(dismissed.unwrap_err().param("reason"), Some("not_now"));
    let landing = fixture.landing();
    assert_eq!(
        (landing.problem, landing.dismissed),
        (Some(CrewLandingProblem::Conflict), None)
    );

    // git that says nothing keeps nobody waiting: the count tells then.
    *fixture.places.slow.lock().unwrap() = Duration::from_secs(60);
    let dismissed = fixture.dismiss().await.unwrap().landing.unwrap().dismissed;
    assert_eq!(dismissed.unwrap().commit, None);
    *fixture.places.slow.lock().unwrap() = Duration::ZERO;
    fixture.crew.goal_changed(&fixture.goal).await;
    assert!(fixture.landing().is_dismissed());
    *fixture.places.ahead.lock().unwrap() = Some(2);
    fixture.crew.goal_changed(&fixture.goal).await;
    assert_eq!(fixture.landing().state, CrewLandingState::Open);
}

#[tokio::test(start_paused = true)]
async fn only_what_blocks_a_landing_can_be_set_aside() {
    let fixture = fixture().await;
    let reason = |error: ApiError| error.param("reason").map(str::to_owned);
    let refused = fixture.dismiss().await.unwrap_err();
    assert_eq!(reason(refused).as_deref(), Some("not_now"), "no branch yet");
    let (_task, _run) = fixture.playing("Codex").await;
    fixture.until_branch().await;
    fixture.crew.goal_changed(&fixture.goal).await;
    let refused = fixture.dismiss().await.unwrap_err();
    assert_eq!(reason(refused).as_deref(), Some("not_now"), "open");
    fixture
        .crew
        .update_project(UpdateCrewProject {
            project: fixture.project.clone(),
            ask_before_landing: Some(true),
            ..UpdateCrewProject::default()
        })
        .await
        .unwrap();
    fixture.lands().await;
    assert_eq!(
        fixture.landing().problem,
        Some(CrewLandingProblem::AskFirst)
    );
    let refused = fixture.dismiss().await.unwrap_err();
    assert_eq!(reason(refused).as_deref(), Some("not_now"), "a question");
}
