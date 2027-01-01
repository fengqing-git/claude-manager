//! Somebody signed in to an account since its Claude Code's sign-in was read last, as one that has
//! ended: nothing is refused for that before it was read once more, and the person's 「再試一次」
//! has it read however lately it was.

use cm_daemon::testing::{next_sign_ins, sign_ins};
use cm_instance::{CliLogin, PlaceSignIn, SignIns};
use cm_model::Provider;
use cm_proto::{AddProvider, ClaudeEngineStanding, CrewEventKind, CrewProblem, SetupState, method};
use serde_json::json;

use crate::account_codex::is_resting;
use crate::common::{codex as accounts, eventually, share};
use crate::interruptions::{end_rest, working};
use crate::support::{Lead, Whole};
use crate::task_limit::asks_for_a_sub_session;

/// Lucky's own sign-in, which works or has ended.
fn own(has_ended: bool) -> SignIns {
    SignIns {
        cli: PlaceSignIn {
            login: CliLogin::Stored,
            email: Some("lucky@example.com".into()),
            has_ended,
            ..PlaceSignIn::default()
        },
        ..SignIns::default()
    }
}

async fn is_known_as(whole: &Whole, standing: ClaudeEngineStanding) -> bool {
    let engines = accounts::status(&whole.cli, whole.lucky).await.engines;
    engines.is_some_and(|engines| engines.cli.state == standing)
}

/// Lucky's Linux runs, and its sign-in was read to have ended.
async fn has_ended(whole: &Whole) {
    accounts::start(&whole.cli, whole.lucky).await;
    // What a boot reads by itself is read by now.
    let setup = || async { accounts::status(&whole.cli, whole.lucky).await.setup };
    eventually(|| async { setup().await == Some(SetupState::Done) }).await;
    sign_ins(whole.data(), whole.lucky, own(true)).unwrap();
    eventually(|| is_known_as(whole, ClaudeEngineStanding::Ended)).await;
}

/// Somebody signs in to it, which nobody has read yet.
fn signs_in(whole: &Whole) {
    next_sign_ins(whole.data(), whole.lucky, own(false)).unwrap();
}

/// A goal with Lucky as 後端.
async fn led(whole: &Whole) -> Lead {
    let project = whole.project().await.id;
    let lucky = json!({ "account": whole.lucky });
    whole.add_member(&project, "後端", lucky).await;
    whole.goal(&project, "Fix the login page").await
}

/// A task of 後端's.
async fn server(lead: &mut Lead) -> String {
    let tasks =
        json!([{"title": "The server", "spec": "Write the server half.", "member": "後端"}]);
    lead.start(tasks).await.remove(0)
}

/// `task` was sent back to wait for its account: whatever that has looked at was looked at.
async fn was_refused(whole: &Whole, task: &str) {
    let has_rested = || async {
        let history = whole.detail(task).await.history;
        history
            .iter()
            .any(|event| event.what == CrewEventKind::Rested)
    };
    eventually(has_rested).await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_member_somebody_signed_in_to_since_starts_its_task() {
    let whole = Whole::start().await;
    let mut lead = led(&whole).await;
    has_ended(&whole).await;
    signs_in(&whole);
    let task = server(&mut lead).await;
    working(&whole, &task, "Write the server half.").await;
    assert!(is_known_as(&whole, ClaudeEngineStanding::Ready).await);
    whole.stop().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn one_refused_a_moment_ago_starts_as_the_person_tries_it_again() {
    let whole = Whole::start_with_codex().await;
    share(&whole.cli, &whole.repo, whole.lucky).await;
    let mut lead = led(&whole).await;
    has_ended(&whole).await;
    let task = server(&mut lead).await;
    let waits = whole.until(&task, "waiting for it", is_resting).await;
    assert_eq!(waits.wait.unwrap().problem, Some(CrewProblem::SignedOut));

    // The refusal itself has it looked at once more.
    was_refused(&whole, &task).await;
    signs_in(&whole);
    // As the test below shows, this has them read, unless they were a moment ago.
    asks_for_a_sub_session(&whole).await;
    assert!(is_known_as(&whole, ClaudeEngineStanding::Ended).await);
    let waits = whole.task(&task).await;
    assert!(is_resting(&waits), "it was read a moment ago: {waits:?}");
    end_rest(&whole, json!({ "helper": whole.lucky })).await;
    working(&whole, &task, "Write the server half.").await;
    whole.stop().await;
}

/// An account with Codex too: a conversation with one agent there may start one with the other.
#[tokio::test(flavor = "multi_thread")]
async fn it_is_read_for_a_conversation_that_may_choose_its_agent() {
    let whole = Whole::start_with_codex().await;
    share(&whole.cli, &whole.repo, whole.lucky).await;
    has_ended(&whole).await;
    signs_in(&whole);
    let answer = asks_for_a_sub_session(&whole).await;
    assert_eq!(answer["answers"]["outcome"], "started", "{answer}");
    assert!(is_known_as(&whole, ClaudeEngineStanding::Ready).await);
    whole.stop().await;
}

/// The same with Antigravity as the other one.
#[tokio::test(flavor = "multi_thread")]
async fn it_is_read_too_where_antigravity_is_the_other_agent() {
    let whole = Whole::start().await;
    let window = accounts::window(&whole.daemon).await;
    let asked = AddProvider {
        instance: whole.lucky.to_string(),
        provider: Provider::Antigravity,
    };
    let added = window.call::<method::InstanceAddProvider>(asked).await;
    let lucky = added.unwrap().instance;
    let has: Vec<_> = lucky.providers().collect();
    assert_eq!(has, [Provider::Claude, Provider::Antigravity]);
    share(&whole.cli, &whole.repo, whole.lucky).await;
    has_ended(&whole).await;
    signs_in(&whole);
    let answer = asks_for_a_sub_session(&whole).await;
    assert_eq!(answer["answers"]["outcome"], "started", "{answer}");
    assert!(is_known_as(&whole, ClaudeEngineStanding::Ready).await);
    whole.stop().await;
}
