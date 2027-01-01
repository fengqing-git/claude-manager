//! The end of a conversation, and of all that runs in it.

use std::time::Duration;

use cm_proto::ProviderSignIn;
use cm_proto::chat::ChatEndReason;
use pretty_assertions::assert_eq;
use tokio::time::{Instant, sleep};

use super::rig::{Rig, Talk, comes_to, new};

async fn busy(rig: &Rig) -> Talk {
    let talk = rig.start(new());
    talk.say("k1", "hold on").await;
    talk.has("agy: Working on it.…").await;
    talk
}

#[tokio::test(start_paused = true)]
async fn one_the_person_ends_is_stopped_and_its_program_with_it() {
    let rig = Rig::new();
    let talk = busy(&rig).await;
    talk.runner.close().await;
    assert_eq!(rig.linux.running(), 0);
    assert_eq!(rig.linux.asked("session/cancel").len(), 1);
    talk.runner.finished().await;
}

#[tokio::test(start_paused = true)]
async fn its_host_is_not_removed_before_that() {
    let rig = Rig::new();
    let talk = busy(&rig).await;
    let began = Instant::now();
    talk.host().until_let_go().await;
    assert_eq!(rig.linux.running(), 0);
    assert!(
        began.elapsed() < Duration::from_secs(1),
        "{:?}",
        began.elapsed()
    );
    talk.runner.finished().await;
}

/// Neither the program nor its keeper says a word any more.
#[tokio::test(start_paused = true)]
async fn one_that_hears_nothing_keeps_nobody_waiting_for_long() {
    let rig = Rig::new();
    let talk = busy(&rig).await;
    rig.linux.is_deaf();
    let began = Instant::now();
    talk.host().until_let_go().await;
    assert!(
        began.elapsed() < Duration::from_secs(6),
        "{:?}",
        began.elapsed()
    );
    talk.runner.finished().await;
    // Another relay sees to it, which nobody waits for.
    comes_to(|| rig.linux.wants().contains(&"end".to_owned())).await;
}

#[tokio::test(start_paused = true)]
async fn one_whose_way_is_broken_is_ended_over_another() {
    let rig = Rig::new();
    let talk = busy(&rig).await;
    for _ in 0..3 {
        rig.opener.refuse_next(cm_proto::ApiError::new(
            cm_proto::ErrorCode::GuestUnreachable,
            "no answer",
        ));
    }
    rig.linux.break_ways();
    comes_to(|| rig.opener.refusals_left() < 3).await;
    talk.runner.close().await;
    talk.runner.finished().await;
    comes_to(|| rig.linux.running() == 0).await;
}

/// The tab, for somebody signed out or suspended (`crate::providers::end_conversations`).
#[tokio::test(start_paused = true)]
async fn a_host_that_is_ended_leaves_no_program() {
    let rig = Rig::new();
    let talk = busy(&rig).await;
    talk.host().end_for_desktop();
    talk.until(|status| status.ended == Some(ChatEndReason::Exited))
        .await;
    comes_to(|| rig.linux.running() == 0).await;
    talk.host().until_ended().await;
}

/// The seconds a sign-out waits for the account's programs.
async fn waited(rig: &Rig) -> u64 {
    let began = Instant::now();
    rig.until_none_runs().await;
    began.elapsed().as_secs()
}

/// Whoever is signed out next would be signed in again by one that still ran.
#[tokio::test(start_paused = true)]
async fn whoever_waits_for_an_accounts_programs_finds_none() {
    for words in ["hello", "hold on"] {
        let rig = Rig::new();
        let talk = rig.start(new());
        talk.say("k1", words).await;
        comes_to(|| rig.linux.prompts().len() == 1).await;
        assert_eq!(waited(&rig).await, 30, "it still runs");
        talk.host().end_for_desktop();
        talk.host().until_ended().await;
        assert_eq!(waited(&rig).await, 0, "{words}");
        assert_eq!(rig.linux.running(), 0, "{words}");
    }
}

fn zoe(plan: Option<&str>) -> ProviderSignIn {
    ProviderSignIn::Account {
        email: Some("zoe@example.com".to_owned()),
        plan: plan.map(str::to_owned),
    }
}

/// Its program cannot be ended for almost a minute, for its folder is not shared any more.
/// `meanwhile` is what becomes of the account once whoever signed out did not wait longer.
async fn with_a_stuck_program(meanwhile: impl FnOnce(&Rig)) -> Rig {
    let rig = Rig::new();
    rig.accounts
        .are_signed_in(rig.account, zoe(Some("Starter")));
    let talk = rig.talked().await;
    rig.opener.unshare(Some(&talk.host().cwd));
    talk.host().end_for_desktop();
    assert_eq!(waited(&rig).await, 30);
    assert_eq!(rig.linux.running(), 1);
    meanwhile(&rig);
    sleep(Duration::from_secs(20)).await;
    assert_eq!((rig.linux.running(), rig.accounts.sign_outs()), (1, 0));
    rig.opener.unshare(None);
    comes_to(|| rig.linux.running() == 0).await;
    sleep(Duration::from_secs(1)).await;
    rig
}

#[tokio::test(start_paused = true)]
async fn a_sign_out_that_a_program_outlived_is_done_again_once_that_is_gone() {
    let signed_out = ProviderSignIn::SignedOut;
    let rig = with_a_stuck_program(|rig| {
        rig.accounts.are_signed_in(rig.account, signed_out);
    });
    assert_eq!(rig.await.accounts.sign_outs(), 1);
    // The program kept its sign-in, and somebody looked: also where it is over by now, or nobody
    // could be asked whose it is.
    let zoes = Some("zoe@example.com".to_owned());
    let nameless = ProviderSignIn::Account {
        email: None,
        plan: None,
    };
    for kept in [zoe(None), nameless, ProviderSignIn::Ended { email: zoes }] {
        let rig = with_a_stuck_program(|rig| {
            rig.accounts
                .are_signed_in(rig.account, ProviderSignIn::SignedOut);
            rig.accounts.are_signed_in(rig.account, kept.clone());
        });
        assert_eq!(rig.await.accounts.sign_outs(), 1, "{kept:?}");
    }
}

#[tokio::test(start_paused = true)]
async fn nobody_is_signed_out_who_did_not_ask_for_it() {
    // Its conversations ended for another reason.
    let rig = with_a_stuck_program(|_| ()).await;
    assert_eq!(rig.accounts.sign_outs(), 0);
    // They signed in again here.
    let rig = with_a_stuck_program(|rig| {
        rig.accounts
            .are_signed_in(rig.account, ProviderSignIn::SignedOut);
        rig.accounts.show_sign_in(rig.account, true);
    });
    let rig = rig.await;
    assert_eq!(rig.accounts.sign_outs(), 0);
    // Or somebody else did, in a terminal.
    let max = ProviderSignIn::Account {
        email: Some("max@example.com".to_owned()),
        plan: None,
    };
    for other in [ProviderSignIn::ApiKey { host: None }, max] {
        let rig = with_a_stuck_program(|rig| {
            rig.accounts.are_signed_in(rig.account, other.clone());
        });
        assert_eq!(rig.await.accounts.sign_outs(), 0, "{other:?}");
    }
}

/// Whoever signs in again here starts programs of their own, which may run for hours.
#[tokio::test(start_paused = true)]
async fn a_sign_out_is_not_put_off_by_what_is_opened_since() {
    let rig = Rig::new();
    rig.accounts.are_signed_in(rig.account, zoe(None));
    let talk = rig.talked().await;
    rig.opener.unshare(Some(&talk.host().cwd));
    talk.host().end_for_desktop();
    assert_eq!(waited(&rig).await, 30);
    rig.accounts
        .are_signed_in(rig.account, ProviderSignIn::SignedOut);
    let other = rig.start_at("/Users/someone/else", new());
    other.say("k1", "hold on").await;
    other.has("agy: Working on it.…").await;
    rig.opener.unshare(None);
    comes_to(|| rig.accounts.sign_outs() == 1).await;
    assert_eq!(rig.linux.running(), 1, "the other goes on");
}

/// A relay that broke off, or never started, ended nothing.
#[tokio::test(start_paused = true)]
async fn a_program_has_its_place_until_its_keeper_said_that_it_is_over() {
    let rig = Rig::new();
    let talk = rig.talked().await;
    rig.linux.cut_ends(2);
    rig.opener.fail_next(cm_proto::ApiError::new(
        cm_proto::ErrorCode::GuestUnreachable,
        "no answer",
    ));
    talk.host().end_for_desktop();
    talk.host().until_ended().await;
    assert_eq!(waited(&rig).await, 3, "a second between two tries");
    assert_eq!(rig.linux.running(), 0);
}

#[tokio::test(start_paused = true)]
async fn nothing_starts_linux_again_to_end_what_it_ran() {
    let rig = Rig::new();
    let talk = rig.talked().await;
    rig.opener.unshare(Some(&talk.host().cwd));
    talk.host().end_for_desktop();
    talk.host().until_ended().await;
    comes_to(|| rig.opener.opened() > 2).await;
    rig.accounts.go_down();
    let opened = rig.opener.opened();
    assert!(waited(&rig).await <= 1, "it is gone with its Linux");
    sleep(Duration::from_secs(60)).await;
    assert_eq!(rig.opener.opened(), opened);
}

/// What can never work is not tried time and again.
#[tokio::test(start_paused = true)]
async fn an_end_that_is_refused_for_good_is_asked_for_once() {
    let rig = Rig::new();
    let talk = rig.talked().await;
    let opened = rig.opener.opened();
    let refusal = cm_proto::ApiError::invalid_request("the app runs this chat");
    rig.opener.refuse_next(refusal);
    talk.host().end_for_desktop();
    talk.host().until_ended().await;
    assert_eq!(waited(&rig).await, 30);
    assert_eq!(rig.opener.opened(), opened + 1);
    rig.accounts.go_down();
    assert!(waited(&rig).await <= 1, "it is gone with its Linux");
}

/// Its memory is not free yet, but nobody is kept from another conversation by that.
#[tokio::test(start_paused = true)]
async fn a_stuck_program_keeps_no_place() {
    let rig = Rig::new();
    rig.accounts.have_limit(1);
    let talk = rig.talked().await;
    rig.opener.unshare(Some(&talk.host().cwd));
    talk.host().end_for_desktop();
    talk.host().until_ended().await;
    sleep(Duration::from_secs(31)).await;
    assert_eq!(rig.linux.running(), 1);
    let other = rig.start_at("/Users/someone/else", new());
    other.say("k1", "hello").await;
    other.after(1).await;
    assert_eq!(rig.linux.running(), 2);
}

#[tokio::test(start_paused = true)]
async fn a_host_nobody_needs_ends_only_once_nothing_works() {
    const LIMIT: Duration = Duration::from_secs(30 * 60);
    for (words, is_ended) in [
        ("hello", true),
        ("behind it", false),
        ("hold on", false),
        ("ask first", false),
    ] {
        let rig = Rig::new();
        let talk = rig.start(new());
        talk.say("k1", words).await;
        comes_to(|| rig.linux.prompts().len() == 1).await;
        sleep(LIMIT * 2).await;
        talk.host().end_idle(LIMIT);
        assert_eq!(talk.host().is_steady(), !is_ended, "{words}");
        if is_ended {
            comes_to(|| rig.linux.running() == 0).await;
            talk.until(|status| status.ended.is_some()).await;
        }
    }
}

/// Its Linux takes a while to stop, which nobody waits for. Its keeper goes with it: nobody looks
/// for one there.
#[tokio::test(start_paused = true)]
async fn one_whose_account_stops_is_over_at_once() {
    let rig = Rig::new();
    let talk = busy(&rig).await;
    rig.accounts.go_down();
    let began = Instant::now();
    rig.linux.is_stopping();
    talk.until(|status| status.ended == Some(ChatEndReason::Exited))
        .await;
    let took = began.elapsed();
    assert!(took < Duration::from_secs(1), "{took:?}");
    rig.linux.stop();
    sleep(Duration::from_secs(60)).await;
    assert_eq!(rig.linux.wants(), ["new"]);
    talk.host().until_ended().await;
}

#[tokio::test(start_paused = true)]
async fn a_removed_host_leaves_no_program() {
    let rig = Rig::new();
    let talk = rig.talked().await;
    talk.host().remove();
    talk.runner.finished().await;
    comes_to(|| rig.linux.running() == 0).await;
}
