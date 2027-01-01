//! An account's Antigravity as one of the crew's workers, beside the Claude of the same account.

use std::sync::Arc;
use std::sync::atomic::Ordering;
use std::time::Duration;

use cm_model::Provider;
use cm_proto::chat::notice;
use cm_proto::{
    AnswerCrewTask, CrewActivityKind, CrewGoalWaitReason, CrewGoalWaiting, CrewProblem,
    CrewQuestionKind, CrewSpeaker, CrewStopCause, CrewStopReason, CrewTaskState, CrewWaitReason,
    CrewWorkerState, NoticeCode, ProviderProblem, TeamMemberName, TeamMemberRef,
};
use jiff::{SignedDuration, Timestamp};
use pretty_assertions::assert_eq;
use serde_json::{Value, json};

use super::codex::{later, param, told, worker};
use super::{Fixture, fixture, setup};
use crate::crew::engine::{End, Failure, Input, Output, Places, Start, account_antigravity};
use crate::crew::fake_agy::{Agys, GEMINI, OTHER, group, quota, signed_in, with_key};
use crate::crew::lead_port::{CrewForLead, LeadChoice};
use crate::crew::workers::SignIn;
use crate::crew::{Crew, Repos, Setup};

/// Of a used-up limit nobody named the end of.
const NO_END: [(&str, &str); 3] = [
    (notice::KIND, notice::USAGE_LIMIT),
    (notice::GROUP, GEMINI),
    (
        notice::DETAIL,
        "You have exhausted your quota on this model.",
    ),
];

/// Lucky has both now, with somebody signed in to its Antigravity, whose own model is one of
/// Gemini's. No card is it yet.
pub(super) async fn bare(fixture: &mut Fixture) -> Arc<Agys> {
    let account = fixture.other;
    let agys = Agys::new();
    agys.sign(account, signed_in());
    agys.picks("gemini-3.1-pro");
    fixture
        .store
        .call(move |store| store.set_has_antigravity(account, true, Timestamp::now()))
        .await
        .unwrap();
    let setup = Setup {
        antigravity: Arc::clone(&agys) as _,
        ..setup(
            &fixture.root,
            &fixture.store,
            &fixture.events,
            &fixture.linux,
        )
    };
    fixture.team = Arc::clone(&setup.team);
    let repos = Arc::clone(&fixture.places) as Arc<dyn Repos>;
    fixture.go_on(Crew::with_repos(setup, repos)).await;
    agys
}

/// 「Far」 is that one, with room for three at once.
async fn agys(fixture: &mut Fixture) -> Arc<Agys> {
    let agys = bare(fixture).await;
    fixture.add("Far", agy(fixture), 3).await;
    agys
}

pub(super) fn agy(fixture: &Fixture) -> TeamMemberRef {
    TeamMemberRef::Antigravity(fixture.other)
}

fn gemini(fixture: &Fixture) -> SignIn {
    SignIn {
        family: Some("Gemini".into()),
        ..agy(fixture).into()
    }
}

fn limit(until: Option<Timestamp>) -> End {
    End::Limit {
        until,
        detail: "The quota of Antigravity's Gemini models in this account is used up.".into(),
    }
}

/// How its run ends on a turn that failed with a notice of those `params`.
fn failed_with(params: &[(&str, &str)]) -> End {
    let params = params.iter().copied();
    let params = params.map(|(key, value)| (key.to_owned(), value.to_owned()));
    account_antigravity::of_turn(&Failure::of(&params.collect()), None)
}

fn signed_out() -> End {
    End::Unavailable {
        problem: CrewProblem::SignedOut,
        detail: "Antigravity in this account is signed out".into(),
    }
}

/// How many of its conversations run at once, and which are at work now.
fn lets(fixture: &Fixture, limit: usize, at_work: &[&str]) {
    let places = Places {
        limit,
        at_work: at_work.iter().map(|host| (*host).to_owned()).collect(),
    };
    let mut all = fixture.engines.places.lock().unwrap();
    all.insert(agy(fixture), places);
}

async fn waits_for(fixture: &Fixture, task: &str, reason: CrewWaitReason) {
    fixture
        .until_that(task, |view| {
            view.wait.as_ref().is_some_and(|wait| wait.reason == reason)
        })
        .await;
}

/// `task` rests with the models it runs on, and neither says until when.
async fn rests_without_an_end(fixture: &Fixture, task: &str) {
    waits_for(fixture, task, CrewWaitReason::Resting).await;
    let view = fixture.view(task).await;
    assert_eq!(view.wait.unwrap().until, None);
    let shown = worker(fixture, &agy(fixture)).await;
    let rests = shown.family_rests.iter();
    let rests: Vec<_> = rests
        .map(|rest| (rest.family.as_str(), rest.until))
        .collect();
    assert_eq!(rests, [("Gemini", None)]);
}

/// The same of every check and pass the App makes by itself in the next `hours`.
async fn nothing_starts_within(fixture: &Fixture, hours: u64) {
    for _ in 0..hours * 4 {
        tokio::time::sleep(Duration::from_secs(15 * 60)).await;
        fixture.crew.check_workers_now().await;
        fixture.crew.watch_quota().await;
        fixture.crew.pass().await;
        assert!(fixture.engines.is_idle().await);
    }
}

#[tokio::test(start_paused = true)]
async fn it_works_beside_the_accounts_claude_and_hands_in_its_report() {
    let mut fixture = fixture().await;
    let _agys = agys(&mut fixture).await;
    let (_, with_claude) = fixture.playing("Front").await;
    let (far, mut run) = fixture.playing("Far").await;
    assert_eq!(run.spec.worker, agy(&fixture));
    assert_eq!(fixture.view(&far).await.worker_name, "Lucky · Antigravity");
    let sent = json!({"task": far, "text": "Mind the footer too."});
    fixture.lead("send", sent).await.unwrap();
    let (id, text, _) = run.message().await;
    assert!(text.contains("footer"), "read while it works: {text}");
    run.delivered(&id).await;
    let report = json!({"outcome": "succeeded", "summary": "The page is there."});
    fixture.member(&far, "report", report).await.unwrap();
    run.turn_ended("Reported.").await;
    let done = fixture.until(&far, CrewTaskState::Done).await;
    assert_eq!(done.summary.as_deref(), Some("The page is there."));
    drop(with_claude);
}

/// The no is said in its tool's answer or as its next words, and it works on with that.
#[tokio::test(start_paused = true)]
async fn a_command_the_lead_turns_down_reaches_it_with_the_reason_and_it_goes_on() {
    let mut fixture = fixture().await;
    let _agys = agys(&mut fixture).await;
    let (task, mut run) = fixture.playing("Far").await;
    let ask = json!({"question": "May I push?", "command": "git push origin HEAD"});
    fixture.member(&task, "ask", ask).await.unwrap();
    run.turn_ended("Asked.").await;
    let asked = fixture.until(&task, CrewTaskState::Asking).await;
    let no = json!({
        "task": task, "approve": false, "question": asked.question.unwrap().id,
        "answer": "The person pushes.",
    });
    fixture.lead("answer", no).await.unwrap();
    let (_, text, _) = run.message().await;
    assert!(text.contains("The person pushes."), "{text}");
    fixture.until(&task, CrewTaskState::Working).await;
}

#[tokio::test(start_paused = true)]
async fn a_used_up_group_rests_its_own_tasks_and_says_which_and_until_when() {
    let mut fixture = fixture().await;
    let agys = agys(&mut fixture).await;
    let account = fixture.other;
    let (first, run) = fixture.playing("Far").await;
    let until = later(60);
    run.end(limit(Some(until)));
    let view = fixture.until_that(&first, |view| view.wait.is_some()).await;
    let wait = view.wait.unwrap();
    assert_eq!(wait.reason, CrewWaitReason::Resting);
    assert_eq!(wait.until.map(|at| at.as_second()), Some(until.as_second()));
    let news = fixture.read_news().await;
    assert!(news.contains("Lucky · Antigravity"), "{news}");
    assert!(news.contains("Gemini"), "{news}");
    // Its other models have limits of their own, and its Claude is another agent.
    let other = json!({"model": "claude-sonnet-4-6"});
    let second = fixture.start_with("Far", other).await;
    assert_eq!(fixture.engines.next().await.spec.task, second);
    let claude = worker(&fixture, &TeamMemberRef::Account(account)).await;
    assert_eq!(claude.state, CrewWorkerState::Ready);

    // Nothing of it goes to anybody else, and it comes back with its window.
    assert!(fixture.engines.is_idle().await);
    agys.reads(account, quota(vec![group(GEMINI, 1, Some(later(300)))]));
    fixture.end_rest_of(&gemini(&fixture), true);
    fixture.crew.check_workers_now().await;
    fixture.crew.pass().await;
    assert_eq!(fixture.engines.next().await.spec.task, first);
}

#[tokio::test(start_paused = true)]
async fn what_it_reads_as_used_up_rests_it_before_any_task_finds_out() {
    let mut fixture = fixture().await;
    let agys = agys(&mut fixture).await;
    let account = fixture.other;
    let read = |gemini| {
        quota(vec![
            group(GEMINI, gemini, Some(later(60))),
            group(OTHER, 20, Some(later(90))),
        ])
    };
    agys.reads(account, read(100));
    let task = fixture.start("Far").await;
    waits_for(&fixture, &task, CrewWaitReason::Resting).await;
    assert!(fixture.engines.is_idle().await);
    let shown = worker(&fixture, &agy(&fixture)).await;
    assert_eq!(shown.state, CrewWorkerState::Ready, "its others go on");
    let windows: Vec<_> = shown
        .windows
        .iter()
        .map(|window| (window.name.as_deref(), window.used_percent))
        .collect();
    assert_eq!(
        windows,
        [(Some("Gemini"), Some(100)), (Some("Claude/GPT"), Some(20))]
    );

    agys.reads(account, read(3));
    fixture.crew.kick();
    assert_eq!(fixture.engines.next().await.spec.task, task);
}

/// A task is tried again on a reading that says so, or on a person's word: never by the clock.
#[tokio::test(start_paused = true)]
async fn a_limit_nobody_knows_the_end_of_is_never_tried_by_itself() {
    let mut fixture = fixture().await;
    let agys = agys(&mut fixture).await;
    let account = fixture.other;
    let (task, run) = fixture.playing("Far").await;
    run.end(limit(None));
    waits_for(&fixture, &task, CrewWaitReason::Resting).await;
    fixture.end_rest_of(&gemini(&fixture), false);
    agys.needed();
    nothing_starts_within(&fixture, 6).await;
    assert!(agys.needed().contains(&account), "its usage is looked at");

    fixture.crew.end_rest(agy(&fixture).into()).await.unwrap();
    assert_eq!(fixture.engines.next().await.spec.task, task);
}

#[tokio::test(start_paused = true)]
async fn at_a_limit_without_an_end_its_usage_is_read_each_half_hour_and_ends_it() {
    let mut fixture = fixture().await;
    let agys = agys(&mut fixture).await;
    let account = fixture.other;
    let (task, run) = fixture.playing("Far").await;
    run.end(failed_with(&NO_END));
    rests_without_an_end(&fixture, &task).await;
    agys.needed();
    let mut read = 0;
    for _ in 0..3 * 60 {
        tokio::time::sleep(Duration::from_secs(60)).await;
        fixture.crew.watch_quota().await;
        read += agys.needed().len();
    }
    assert!((5..=7).contains(&read), "{read} times in three hours");

    fixture.end_rest_of(&gemini(&fixture), false);
    let reads = |gemini| {
        let gemini = group(GEMINI, gemini, None);
        agys.reads(account, quota(vec![gemini, group(OTHER, 20, None)]));
    };
    reads(100);
    nothing_starts_within(&fixture, 1).await;
    rests_without_an_end(&fixture, &task).await;
    reads(40);
    fixture.crew.check_workers_now().await;
    fixture.crew.pass().await;
    assert_eq!(fixture.engines.next().await.spec.task, task);
}

/// Of a key nobody can read what is left.
#[tokio::test(start_paused = true)]
async fn with_a_key_a_limit_without_an_end_lasts_until_somebody_has_it_tried() {
    let mut fixture = fixture().await;
    let agys = agys(&mut fixture).await;
    agys.sign(fixture.other, with_key());
    let (task, run) = fixture.playing("Far").await;
    run.end(failed_with(&NO_END));
    rests_without_an_end(&fixture, &task).await;
    fixture.end_rest_of(&gemini(&fixture), false);
    nothing_starts_within(&fixture, 6).await;
    assert!(agys.needed().is_empty(), "nothing is asked in vain");
    rests_without_an_end(&fixture, &task).await;

    fixture.crew.end_rest(agy(&fixture).into()).await.unwrap();
    assert_eq!(fixture.engines.next().await.spec.task, task);
}

/// Whether they had started or not: only the user gives them to another account's.
#[tokio::test(start_paused = true)]
async fn at_its_limit_it_leaves_its_tasks_to_no_other_accounts() {
    let mut fixture = fixture().await;
    let boss = fixture.account;
    fixture
        .store
        .call(move |store| store.set_has_antigravity(boss, true, Timestamp::now()))
        .await
        .unwrap();
    let agys = agys(&mut fixture).await;
    agys.sign(boss, signed_in());
    let others = TeamMemberRef::Antigravity(boss);
    fixture.add("Near", others.clone(), 3).await;
    let (first, run) = fixture.playing("Far").await;
    run.end(failed_with(&NO_END));
    waits_for(&fixture, &first, CrewWaitReason::Resting).await;
    let second = fixture.start("Far").await;
    nothing_starts_within(&fixture, 6).await;
    for task in [&first, &second] {
        rests_without_an_end(&fixture, task).await;
        assert_eq!(fixture.view(task).await.member_name, "Far");
    }

    let third = fixture.start("Near").await;
    let run = fixture.engines.next().await;
    assert_eq!(run.spec.task, third);
    assert_eq!(run.spec.worker, others);
}

/// Where it leads a goal, the goal waits for as long as this says so.
#[tokio::test(start_paused = true)]
async fn a_lead_at_a_limit_without_an_end_rests_until_its_usage_or_somebody_ends_it() {
    for has_key in [false, true] {
        let mut fixture = fixture().await;
        let agys = bare(&mut fixture).await;
        let (account, own) = (fixture.other, agy(&fixture));
        if has_key {
            agys.sign(account, with_key());
        }
        let rests = || CrewForLead::resting(&*fixture.crew, &own, LeadChoice::default());
        assert_eq!(rests(), None);
        let core: &dyn CrewForLead = &*fixture.crew;
        core.limited(&own, LeadChoice::default(), None, false);
        assert_eq!(rests(), Some(None));
        fixture.end_rest_of(&gemini(&fixture), false);
        agys.needed();
        nothing_starts_within(&fixture, 6).await;
        assert_eq!(
            rests(),
            Some(None),
            "its hour is over, and that ends nothing"
        );
        assert_eq!(agys.needed().contains(&account), !has_key);

        if has_key {
            fixture.crew.end_rest(own.clone().into()).await.unwrap();
        } else {
            agys.reads(account, quota(vec![group(GEMINI, 40, Some(later(60)))]));
            fixture.crew.check_workers_now().await;
        }
        assert_eq!(rests(), None, "{has_key}");
    }
}

#[tokio::test(start_paused = true)]
async fn one_nobody_is_signed_in_to_says_so_itself_and_works_again_once_somebody_is() {
    let mut fixture = fixture().await;
    let agys = agys(&mut fixture).await;
    let account = fixture.other;
    let (task, run) = fixture.playing("Far").await;
    agys.sign(account, cm_proto::ProviderSignIn::SignedOut);
    run.end(signed_out());
    fixture.until(&task, CrewTaskState::Waiting).await;
    let down = worker(&fixture, &agy(&fixture)).await;
    assert_eq!(down.state, CrewWorkerState::Unavailable);
    assert_eq!(down.problem, Some(CrewProblem::SignedOut));
    assert!(down.detail.unwrap().contains("Antigravity"));
    let claude = worker(&fixture, &TeamMemberRef::Account(account)).await;
    assert_eq!(claude.problem, None, "its Claude is another sign-in");
    let news = fixture.read_news().await;
    assert!(news.contains("Lucky · Antigravity"), "{news}");
    assert!(!news.contains("Lucky · Claude"), "{news}");
    nothing_starts_within(&fixture, 2).await;

    agys.sign(account, signed_in());
    fixture.crew.check_workers_now().await;
    fixture.crew.pass().await;
    assert_eq!(fixture.engines.next().await.spec.task, task);
}

/// A key the service refused is kept as it is: only another one, or a person's word, has a task
/// try. Whether the account noted the refusal too makes no difference.
#[tokio::test(start_paused = true)]
async fn a_refused_key_is_not_tried_again_until_there_is_another() {
    for is_noted in [false, true] {
        let mut fixture = fixture().await;
        let agys = agys(&mut fixture).await;
        let account = fixture.other;
        agys.sign(account, with_key());
        let (task, run) = fixture.playing("Far").await;
        if is_noted {
            let refused = ProviderProblem::KeyRefused {
                words: "No.".into(),
                at: Timestamp::now(),
            };
            agys.has(account, Some(refused));
        }
        run.end(End::Unavailable {
            problem: CrewProblem::SignedOut,
            detail: "The key kept for Antigravity in this account was refused.".into(),
        });
        waits_for(&fixture, &task, CrewWaitReason::Resting).await;
        // A reading of anything else of the account's is no news of its key.
        agys.reads(account, quota(Vec::new()));
        nothing_starts_within(&fixture, 3).await;
        agys.sign(account, with_key());
        fixture.crew.check_workers_now().await;
        fixture.crew.pass().await;
        assert_eq!(fixture.engines.next().await.spec.task, task, "{is_noted}");
    }
}

#[tokio::test(start_paused = true)]
async fn an_account_google_switched_off_stays_the_persons_to_settle() {
    let mut fixture = fixture().await;
    let agys = agys(&mut fixture).await;
    let account = fixture.other;
    let (task, run) = fixture.playing("Far").await;
    let suspended = ProviderProblem::Suspended {
        words: "This service has been disabled.".into(),
        appeal_page: None,
        at: Timestamp::now(),
    };
    agys.has(account, Some(suspended));
    run.end(End::Unavailable {
        problem: CrewProblem::CannotStart,
        detail: "Google switched Antigravity off for this account.".into(),
    });
    waits_for(&fixture, &task, CrewWaitReason::Resting).await;
    let members = fixture.lead("members", json!({})).await.unwrap();
    let far = card(&members, "Far");
    assert!(far["detail"].as_str().unwrap().contains("Google"), "{far}");
    let recovers = far["recovers"].as_str().unwrap();
    assert!(recovers.contains("only once the person"), "{recovers}");
    nothing_starts_within(&fixture, 3).await;

    // The person said in the account's settings that it is over.
    agys.has(account, None);
    fixture.crew.check_workers_now().await;
    fixture.crew.pass().await;
    assert_eq!(fixture.engines.next().await.spec.task, task);
}

fn card<'a>(members: &'a Value, name: &str) -> &'a Value {
    let mut cards = members["members"].as_array().unwrap().iter();
    cards.find(|card| card["name"] == name).unwrap()
}

#[tokio::test(start_paused = true)]
async fn members_says_of_a_key_that_nobody_knows_what_is_left() {
    let mut fixture = fixture().await;
    let agys = agys(&mut fixture).await;
    let account = fixture.other;
    agys.reads(account, quota(vec![group(GEMINI, 40, Some(later(60)))]));
    let read = fixture.lead("members", json!({})).await.unwrap();
    let far = card(&read, "Far");
    assert_eq!(far["usage"][0]["used_percent"], 40, "{far}");
    assert_eq!(far.get("usage_unknown"), None, "{far}");

    agys.sign(account, with_key());
    agys.reads(account, quota(Vec::new()));
    let read = fixture.lead("members", json!({})).await.unwrap();
    let far = card(&read, "Far");
    assert_eq!(far.get("usage"), None, "{far}");
    let unknown = far["usage_unknown"].as_str().unwrap();
    assert!(unknown.contains("API key") && unknown.contains("Try now"));
    assert_eq!(card(&read, "Front").get("usage_unknown"), None);
}

/// What failed otherwise stops the task, for somebody to look at: nothing tries it again.
#[tokio::test(start_paused = true)]
async fn a_turn_that_failed_stops_its_task_at_once() {
    let mut fixture = fixture().await;
    let _agys = agys(&mut fixture).await;
    let (task, run) = fixture.playing("Far").await;
    run.end(End::Exited {
        detail: "Antigravity's turn failed, and nothing is tried again by itself.".into(),
    });
    let view = fixture.until(&task, CrewTaskState::Stopped).await;
    assert_eq!(view.stop.unwrap().reason, CrewStopReason::Exited);
    nothing_starts_within(&fixture, 1).await;

    let sent = json!({"task": task, "text": "Go on."});
    fixture.lead("send", sent).await.unwrap();
    let run = fixture.engines.next().await;
    assert_eq!(run.spec.task, task);
    assert!(matches!(run.spec.start, Start::Resume { .. }));
}

/// The connection is gone for a while, as when the computer slept, or the model has no room just
/// now: nobody has to be there.
#[tokio::test(start_paused = true)]
async fn what_is_over_by_itself_is_tried_again_a_few_times_before_its_task_stops() {
    let not_reached = "Connection lost \u{b7} There was a network issue connecting to the server, \
                       please try again.";
    let no_room = "Overloaded \u{b7} Error 429, Message: No capacity available for this model on \
                   the server, Status: RESOURCE_EXHAUSTED, Details: [MODEL_CAPACITY_EXHAUSTED]";
    for (words, cause) in [(not_reached, Some(CrewStopCause::Network)), (no_room, None)] {
        let failed = || failed_with(&[(notice::DETAIL, words)]);
        let mut fixture = fixture().await;
        let _agys = agys(&mut fixture).await;
        let (task, mut run) = fixture.playing("Far").await;
        for wait in [10, 60, 300] {
            run.end(failed());
            let view = fixture
                .until_that(&task, |view| {
                    let doing = view.activity.as_ref().map(|doing| doing.kind);
                    doing == Some(CrewActivityKind::Retrying)
                        || view.state != CrewTaskState::Working
                })
                .await;
            assert_eq!(view.state, CrewTaskState::Working, "{words}: {view:?}");
            let before = tokio::time::Instant::now();
            run = fixture.engines.next().await;
            let waited = before.elapsed().as_secs();
            assert!((wait - 1..=wait + 1).contains(&waited), "after {waited} s");
            assert_eq!(run.spec.task, task);
            assert!(matches!(&run.spec.start, Start::Resume { session, .. } if session == "s-1"));
            run.started("s-1").await;
        }
        run.end(failed());
        let view = fixture.until(&task, CrewTaskState::Stopped).await;
        let stop = view.stop.unwrap();
        assert_eq!((stop.reason, stop.cause), (CrewStopReason::Error, cause));
        nothing_starts_within(&fixture, 1).await;
    }
}

/// Google answers 429 to that, too.
#[tokio::test(start_paused = true)]
async fn a_used_up_limit_rests_until_google_said_and_is_not_tried_before() {
    let mut fixture = fixture().await;
    let _agys = agys(&mut fixture).await;
    let (task, run) = fixture.playing("Far").await;
    let until = later(300);
    run.end(failed_with(&[
        (notice::KIND, notice::USAGE_LIMIT),
        (notice::GROUP, "gemini"),
        (notice::RESETS_AT, &until.to_string()),
        (
            notice::DETAIL,
            "Error 429, Message: You have exhausted your capacity on this model, Status: \
             RESOURCE_EXHAUSTED, Details: [QUOTA_EXHAUSTED]",
        ),
    ]));
    waits_for(&fixture, &task, CrewWaitReason::Resting).await;
    let wait = fixture.view(&task).await.wait.unwrap();
    assert_eq!(wait.until.map(|at| at.as_second()), Some(until.as_second()));
    nothing_starts_within(&fixture, 1).await;
}

/// The account's limit is about its Antigravity alone: the others of the account start.
#[tokio::test(start_paused = true)]
async fn a_task_beyond_the_accounts_limit_stands_in_line_and_starts_as_a_place_is_free() {
    let mut fixture = fixture().await;
    let _agys = agys(&mut fixture).await;
    lets(&fixture, 2, &["the-persons"]);
    let (first, run) = fixture.playing("Far").await;
    let second = fixture.start("Far").await;
    let third = fixture.start("Far").await;
    let place = async |task: &str| {
        waits_for(&fixture, task, CrewWaitReason::Chats).await;
        let wait = fixture.view(task).await.wait.unwrap();
        (wait.position, wait.queue)
    };
    assert_eq!(place(&second).await, (Some(1), Some(2)));
    assert_eq!(place(&third).await, (Some(2), Some(2)));
    let front = fixture.start("Front").await;
    let beside = fixture.engines.next().await;
    assert_eq!(beside.spec.task, front);
    assert!(fixture.engines.is_idle().await);
    assert_eq!(fixture.news(), "", "nothing stopped, and nothing is wrong");

    // The first is done; its conversation, open still, rests and holds no place.
    let report = json!({"outcome": "succeeded", "summary": "x"});
    fixture.member(&first, "report", report).await.unwrap();
    run.turn_ended("x").await;
    fixture.until(&first, CrewTaskState::Done).await;
    let next = fixture.engines.next().await;
    assert_eq!(next.spec.task, second);
    assert!(fixture.engines.is_idle().await);

    // The person's own ended: the next look finds its place, without anything of the crew's.
    lets(&fixture, 2, &[]);
    fixture.crew.check_chats().await;
    assert_eq!(fixture.engines.next().await.spec.task, third);
}

/// Taken by somebody else just as it started: that is no failure either.
#[tokio::test(start_paused = true)]
async fn one_that_loses_its_place_as_it_starts_waits_for_the_next() {
    let mut fixture = fixture().await;
    let _agys = agys(&mut fixture).await;
    lets(&fixture, 1, &[]);
    let task = fixture.start("Far").await;
    let run = fixture.engines.next().await;
    lets(&fixture, 1, &["the-persons"]);
    run.end(End::ChatsFull);
    waits_for(&fixture, &task, CrewWaitReason::Chats).await;
    for _ in 0..4 {
        fixture.crew.check_chats().await;
        assert!(fixture.engines.is_idle().await);
    }
    assert_eq!(fixture.view(&task).await.state, CrewTaskState::Waiting);
    lets(&fixture, 1, &[]);
    fixture.crew.check_chats().await;
    assert_eq!(fixture.engines.next().await.spec.task, task);
}

/// The person waits for their goal's 駕駛員, and tasks could take each place that is free.
#[tokio::test(start_paused = true)]
async fn a_goal_whose_lead_waits_for_a_place_gets_it_before_any_task() {
    let mut fixture = fixture().await;
    let _agys = agys(&mut fixture).await;
    lets(&fixture, 1, &[]);
    let first = fixture.start("Far").await;
    let run = fixture.engines.next().await;
    let second = fixture.start("Far").await;
    waits_for(&fixture, &second, CrewWaitReason::Chats).await;
    let waits = |is_in_line: bool| {
        let waiting = is_in_line.then(|| CrewGoalWaiting {
            reason: CrewGoalWaitReason::Chats,
            worker: Some(TeamMemberName {
                worker: agy(&fixture),
                name: "Lucky · Antigravity".into(),
            }),
            until: None,
            detail: None,
            why: None,
            short: None,
            wider: None,
        });
        let mut state = fixture.crew.state();
        state.goals.get_mut(&fixture.goal).unwrap().waiting = waiting;
    };
    waits(true);
    let before = fixture.leads.looks_in_line.load(Ordering::SeqCst);
    let report = json!({"outcome": "succeeded", "summary": "x"});
    fixture.member(&first, "report", report).await.unwrap();
    run.turn_ended("x").await;
    fixture.until(&first, CrewTaskState::Done).await;
    assert!(fixture.engines.is_idle().await, "the place is the goal's");
    let after = fixture.leads.looks_in_line.load(Ordering::SeqCst);
    assert!(after > before, "its lead is told to look");

    // It has its place, and gave it up again.
    waits(false);
    fixture.crew.check_chats().await;
    assert_eq!(fixture.engines.next().await.spec.task, second);
}

/// Nobody's words answer what it asks itself: that is on a card in its conversation, for it has
/// no terminal; and the reminder leads there.
#[tokio::test(start_paused = true)]
async fn what_it_asks_itself_is_the_persons_to_answer_on_its_card() {
    for kind in [
        CrewQuestionKind::Plan,
        CrewQuestionKind::Permission,
        CrewQuestionKind::Question,
    ] {
        let mut fixture = fixture().await;
        let _agys = agys(&mut fixture).await;
        let (task, mut run) = fixture.playing("Far").await;
        run.say(Output::Needs {
            kind,
            text: "May it?".into(),
            options: Vec::new(),
        })
        .await;
        let view = fixture.until(&task, CrewTaskState::Asking).await;
        let refused = fixture
            .lead("answer", json!({"task": task, "answer": "yes"}))
            .await
            .unwrap();
        assert_eq!(refused["answered"], false, "{refused}");
        for said in ["why", "next"] {
            let said = refused[said].as_str().unwrap();
            assert!(said.contains("on the card in its conversation"), "{said}");
            assert!(!said.contains("terminal"), "{said}");
        }
        let question = view.question.unwrap();
        let params = AnswerCrewTask {
            task: task.clone(),
            question: question.id,
            answer: "yes".into(),
        };
        let error = fixture.crew.answer(params, CrewSpeaker::You).await;
        assert_eq!(error.unwrap_err().param("reason"), Some("in_terminal"));
        assert!(run.is_quiet(), "{kind:?}: nothing reached it");
        if kind == CrewQuestionKind::Permission {
            let mut events = fixture.events.subscribe();
            let due = question.at + SignedDuration::from_mins(11);
            fixture.crew.remind_held(due).await;
            let notice = told(&mut events, NoticeCode::CrewTerminalWaits).expect("reminded");
            assert_eq!(param(&notice, "place"), Some("conversation"));
        }
    }
}

#[tokio::test(start_paused = true)]
async fn another_member_takes_its_task_over_and_it_another_members() {
    let mut fixture = fixture().await;
    let _agys = agys(&mut fixture).await;
    for (from, to) in [("Far", "Front"), ("Front", "Far")] {
        let (task, mut run) = fixture.playing(from).await;
        let moved = json!({"task": task, "member": to});
        fixture.lead("move", moved).await.unwrap();
        assert!(matches!(run.heard().await, Input::Stop), "{from}");
        run.end(End::Stopped);
        let next = fixture.engines.next().await;
        assert_eq!(next.spec.task, task);
        assert_eq!(next.spec.worker.provider(), provider_of(to), "{from}");
        assert!(matches!(next.spec.start, Start::Fresh { .. }), "{from}");
        next.end(End::Stopped);
    }
}

fn provider_of(member: &str) -> Option<Provider> {
    Some(match member {
        "Far" => Provider::Antigravity,
        _ => Provider::Claude,
    })
}

#[tokio::test(start_paused = true)]
async fn a_nearly_full_group_is_told_with_whose_it_is() {
    let mut fixture = fixture().await;
    let agys = agys(&mut fixture).await;
    let account = fixture.other;
    let (_, _run) = fixture.playing("Far").await;
    let mut events = fixture.events.subscribe();
    let read = quota(vec![
        group(GEMINI, 92, Some(later(60))),
        group(OTHER, 5, Some(later(60))),
    ]);
    agys.reads(account, read);
    fixture.crew.watch_quota().await;
    let notice = told(&mut events, NoticeCode::CrewQuotaNearlyFull).expect("the person is told");
    assert_eq!(notice.instance, Some(account));
    assert_eq!(param(&notice, "name"), Some("Lucky (Gemini)"));
    assert_eq!(param(&notice, "provider"), Some("antigravity"));
}
