//! Rests of an account that works with an API by now (`docs/crew.md`〈失敗〉): one of the plan it
//! had is over, as no reading ever says so, and one of the API itself is not.

use cm_proto::{
    ClaudeEngine, ClaudeEngineStanding, ClaudeSignInKind, CrewTaskState, CrewWorkerState,
};
use jiff::{SignedDuration, Timestamp};
use pretty_assertions::assert_eq;

use super::play::Played;
use super::{Fixture, fixture};
use crate::crew::engine::End;

/// A limit that resets days from now.
fn limit() -> End {
    End::Limit {
        until: Some(Timestamp::now() + SignedDuration::from_hours(5 * 24)),
        detail: "limit reached".into(),
    }
}

/// One where Front's account was read to work with its plan, and does several tasks at once.
async fn on_its_plan() -> Fixture {
    let fixture = fixture().await;
    fixture.has_both(ClaudeEngineStanding::Ready);
    fixture.front_works_with(None).await;
    fixture
}

impl Fixture {
    /// Front's account works with an API from now on, as its sign-ins were read.
    fn front_gets_a_key(&self) {
        self.front_signs_in_with(ClaudeSignInKind::Api);
    }

    fn front_signs_in_with(&self, kind: ClaudeSignInKind) {
        self.has_both(ClaudeEngineStanding::Ready);
        let mut linux = self.linux.engines.lock().unwrap();
        let (_, engines) = linux.get_mut(&self.other).unwrap();
        engines.cli.sign_in_kind = Some(kind);
    }

    /// `run`, which does `task`, meets the limit.
    async fn is_limited(&self, task: &str, run: Played) {
        run.end(limit());
        self.until(task, CrewTaskState::Waiting).await;
    }

    async fn looks(&self) {
        self.crew.check_workers_now().await;
        self.crew.pass().await;
    }

    async fn front_rests(&self, why: &str) {
        for _ in 0..3 {
            self.looks().await;
            assert!(self.engines.is_idle().await, "{why}");
        }
        let shown = self.front_worker().await;
        assert_eq!(shown.state, CrewWorkerState::Resting, "{why}");
    }
}

#[tokio::test(start_paused = true)]
async fn a_rest_of_the_plan_is_over_with_an_api_and_only_once() {
    let mut fixture = on_its_plan().await;
    let (task, run) = fixture.playing("Front").await;
    fixture.is_limited(&task, run).await;
    let another = fixture.start("Front").await;
    fixture.front_rests("the plan resets in days").await;

    fixture.front_gets_a_key();
    fixture.looks().await;
    let tries = fixture.engines.next().await;
    assert!([&task, &another].contains(&&tries.spec.task));
    assert!(fixture.engines.is_idle().await, "one of them tries");

    // Its API has nothing left either.
    let tried = tries.spec.task.clone();
    fixture.is_limited(&tried, tries).await;
    fixture.front_rests("the API's own").await;
    fixture.restart().await;
    fixture.front_rests("the API's own, after a restart").await;
}

#[tokio::test(start_paused = true)]
async fn the_rest_is_over_for_all_once_the_one_that_tries_got_somewhere() {
    let fixture = on_its_plan().await;
    let (task, run) = fixture.playing("Front").await;
    fixture.is_limited(&task, run).await;
    let another = fixture.start("Front").await;
    fixture.front_gets_a_key();
    fixture.looks().await;
    let tries = fixture.engines.next().await;
    assert!(fixture.engines.is_idle().await);
    tries.started("s-1").await;
    tries.turn_ended("done").await;
    let follows = fixture.engines.next().await;
    let mut went_on = [tries.spec.task.as_str(), follows.spec.task.as_str()];
    let mut both = [task.as_str(), another.as_str()];
    went_on.sort_unstable();
    both.sort_unstable();
    assert_eq!(went_on, both);
}

#[tokio::test(start_paused = true)]
async fn a_new_daemon_knows_a_rest_of_the_plan() {
    let mut fixture = on_its_plan().await;
    let (task, run) = fixture.playing("Front").await;
    fixture.is_limited(&task, run).await;
    fixture.restart().await;
    fixture.front_rests("it still has its plan").await;
    fixture.front_gets_a_key();
    fixture.looks().await;
    assert_eq!(fixture.engines.next().await.spec.task, task);
}

#[tokio::test(start_paused = true)]
async fn a_rest_of_the_api_itself_stays() {
    let mut fixture = on_its_plan().await;
    fixture.front_gets_a_key();
    let (task, run) = fixture.playing("Front").await;
    fixture.is_limited(&task, run).await;
    fixture.front_rests("the API's own").await;
    fixture.restart().await;
    fixture.front_rests("the API's own, after a restart").await;
}

/// It may be the API's own: only its end, or the person, ends it.
#[tokio::test(start_paused = true)]
async fn a_rest_nobody_knows_the_sign_in_of_stays() {
    let mut fixture = fixture().await;
    let (task, run) = fixture.playing("Front").await;
    fixture.is_limited(&task, run).await;
    fixture.front_gets_a_key();
    fixture.front_rests("its account was never read").await;
    fixture.restart().await;
    fixture.front_rests("nor known after a restart").await;
}

/// Claude Code works with something it does not say the kind of, an API maybe.
#[tokio::test(start_paused = true)]
async fn a_rest_of_a_sign_in_of_an_unsure_kind_stays() {
    let fixture = on_its_plan().await;
    fixture.front_signs_in_with(ClaudeSignInKind::Unsure);
    let (task, run) = fixture.playing("Front").await;
    fixture.is_limited(&task, run).await;
    fixture.front_gets_a_key();
    fixture.front_rests("it may be the API's own").await;
}

/// A program goes on with what it began with: the limit is the plan's still.
#[tokio::test(start_paused = true)]
async fn a_limit_of_what_began_with_the_plan_is_the_plans_whenever_it_is_met() {
    let fixture = on_its_plan().await;
    let (task, run) = fixture.playing("Front").await;
    fixture.front_gets_a_key();
    fixture.is_limited(&task, run).await;
    fixture.looks().await;
    let tries = fixture.engines.next().await;
    assert_eq!(tries.spec.task, task);
    fixture.is_limited(&task, tries).await;
    fixture.front_rests("the API's own").await;
}

#[tokio::test(start_paused = true)]
async fn an_api_ends_no_rest_of_claude_desktops_account() {
    let fixture = on_its_plan().await;
    fixture.front_works_with(Some(ClaudeEngine::Desktop)).await;
    let (task, run) = fixture.playing("Front").await;
    fixture.is_limited(&task, run).await;
    fixture.front_gets_a_key();
    for _ in 0..3 {
        fixture.looks().await;
        assert!(fixture.engines.is_idle().await);
    }
    let shown = fixture.front_worker().await;
    assert_eq!(shown.state, CrewWorkerState::Ready, "Claude Code's own");
    assert_eq!(shown.desktop.unwrap().state, CrewWorkerState::Resting);
}
