//! An account's agy as its clients see it, against an in-process daemon with the simulated
//! runtime: installed as Linux comes up, there while Linux is off and after the daemon started
//! again, what keeps it from working, its models and its quota, the limit on its conversations,
//! its instructions, and giving an account agy or taking it out again.
#![cfg(all(feature = "fake", unix))]
#![allow(clippy::unwrap_used)]

mod common;

use std::time::Duration;

use cm_daemon::testing::{self, AgyHeard, AgyPerson};
use cm_instance::AgyError;
use cm_model::Provider;
use cm_proto::{
    AddProvider, ErrorCode, Event, InstanceState, ProviderChatLimit, ProviderProblem,
    ProviderSetup, ProviderStatus, ProviderTarget, QuotaWindowKind, SaveProviderInstructions,
    StartInstance, method,
};
use common::agy::{AGY, KEY, VERSION, Work, ZOE, account, agy, by_key, signed_out, with_key};
use common::codex::{create_with, start, status, stop, view};
use common::{eventually, next_event};

fn suspended() -> ProviderProblem {
    ProviderProblem::Suspended {
        words: "This service has been disabled in this account for violation of Terms of \
                Service."
            .into(),
        appeal_page: Some("https://support.example.com/appeal".into()),
        at: jiff::Timestamp::UNIX_EPOCH,
    }
}

fn is_ready(agy: &ProviderStatus) -> bool {
    agy.setup == ProviderSetup::Ready && agy.sign_in == signed_out()
}

/// How often agy was asked for this since a test last wanted to know.
fn times(work: &Work, words: &str) -> usize {
    let runs = work.guest().take_runs();
    runs.iter().filter(|run| *run == words).count()
}

#[tokio::test]
async fn it_is_installed_as_linux_comes_up_and_there_from_then_on() {
    let work = Work::new().await;
    let new = work.agy().await;
    assert_eq!((new.setup, new.version), (ProviderSetup::Waiting, None));
    let mut events = work.window.subscribe(None).await.unwrap();
    start(&work.window, work.id).await;
    let mut steps: Vec<ProviderSetup> = Vec::new();
    while steps.last() != Some(&ProviderSetup::Ready) {
        let told = |event: &Event| matches!(event, Event::InstanceStatus(_));
        let Event::InstanceStatus(changed) = next_event(&mut events, told).await else {
            unreachable!();
        };
        let mut shown = changed.status.providers.into_iter();
        let shown = shown.find(|shown| shown.provider == AGY).unwrap();
        if steps.last() != Some(&shown.setup) {
            steps.push(shown.setup);
        }
    }
    let half_way = ProviderSetup::Installing { percent: Some(50) };
    assert!(steps.contains(&half_way), "{steps:?}");
    work.until(is_ready).await;
    let installed = work.agy().await;
    assert_eq!(installed.version.as_deref(), Some(VERSION));

    stop(&work.window, work.id).await;
    assert_eq!(work.agy().await, installed);
    let work = work.restart().await;
    assert_eq!(work.agy().await, installed);
    let state = status(&work.window, work.id).await.state;
    assert_eq!(state, InstanceState::Stopped);
    work.daemon.stop().await;
}

#[tokio::test]
async fn an_installation_that_fails_says_why_and_is_tried_again_when_asked() {
    let work = Work::new().await;
    let trouble = AgyError::NotInstalled("no network".into());
    work.guest().trouble(Some(trouble));
    start(&work.window, work.id).await;
    let has_failed = |agy: &ProviderStatus| matches!(agy.setup, ProviderSetup::Failed { .. });
    work.until(has_failed).await;
    let refused = work.ready().await.unwrap_err();
    assert_eq!(refused.code, ErrorCode::ProviderNotInstalled);
    assert_eq!(refused.param("detail"), Some("no network"));
    work.guest().trouble(None);
    work.ask::<method::ProviderRefresh>().await.unwrap();
    work.until(is_ready).await;
    work.daemon.stop().await;
}

#[tokio::test]
async fn a_conversation_with_it_starts_linux_and_waits() {
    let work = Work::new().await;
    let refused = work.ready().await.unwrap_err();
    assert_eq!(refused.code, ErrorCode::ProviderSignedOut);
    assert_eq!(refused.param("account"), Some("claude1"));
    let state = status(&work.window, work.id).await.state;
    assert_eq!(state, InstanceState::Running);
    work.sign_in(with_key(KEY, None)).await.unwrap();
    stop(&work.window, work.id).await;
    work.ready().await.unwrap();
    let state = status(&work.window, work.id).await.state;
    assert_eq!(state, InstanceState::Running);
    work.daemon.stop().await;
}

#[tokio::test]
async fn a_suspended_account_is_left_alone_until_the_person_says_so() {
    let work = Work::signed_in(ZOE).await;
    eventually(|| async { work.quota().await.is_some() }).await;
    work.hear(AgyHeard::Problem(suspended()));
    work.until(|agy| agy.problem == Some(suspended())).await;
    let work = work.restart().await;
    assert_eq!(work.agy().await.problem, Some(suspended()), "it is kept");
    let refused = work.ready().await.unwrap_err();
    assert_eq!(refused.code, ErrorCode::ProviderSuspended);
    assert_eq!(
        refused.param("page"),
        Some("https://support.example.com/appeal")
    );
    let state = status(&work.window, work.id).await.state;
    assert_eq!(state, InstanceState::Stopped, "nothing starts for it");

    start(&work.window, work.id).await;
    work.until(|agy| agy.setup == ProviderSetup::Ready).await;
    work.ask::<method::ProviderRefresh>().await.unwrap();
    testing::need_agy_quota(work.daemon.paths.data_dir(), work.id).unwrap();
    work.models().await;
    // One that was under way when it was heard says nothing about it.
    work.hear(AgyHeard::Worked);
    tokio::time::sleep(Duration::from_millis(300)).await;
    assert_eq!(work.agy().await.problem, Some(suspended()));
    assert_eq!(work.guest().take_runs(), [""; 0], "Google is not asked");

    let shown = work.ask::<method::ProviderTryAgain>().await.unwrap();
    assert_eq!((shown.problem, shown.sign_in), (None, account(ZOE)));
    work.ready().await.unwrap();
    work.daemon.stop().await;
}

/// Nobody has a conversation with it, so only a look can tell.
#[tokio::test]
async fn a_suspension_that_a_look_finds_is_one_too() {
    let is_suspended = |agy: &ProviderStatus| {
        matches!(&agy.problem, Some(ProviderProblem::Suspended { words, appeal_page, .. })
            if words.contains("This service has been disabled") && appeal_page.is_none())
    };
    let work = Work::signed_in(ZOE).await;
    work.guest().set_person(AgyPerson::SwitchedOff);
    // A little later than the look that this account began with.
    tokio::time::sleep(Duration::from_millis(2_100)).await;
    work.guest().take_runs();
    let looked = work.ask::<method::ProviderRefresh>().await.unwrap();
    assert!(is_suspended(&looked), "{looked:?}");
    assert_eq!(looked.sign_in, account(ZOE), "they are signed in still");
    let first = work.guest().take_runs();
    assert_eq!(first, ["login --status"], "nothing else is asked then");
    let refused = work.ready().await.unwrap_err();
    assert_eq!(refused.code, ErrorCode::ProviderSuspended);
    tokio::time::sleep(Duration::from_millis(2_100)).await;
    work.ask::<method::ProviderRefresh>().await.unwrap();
    assert_eq!(work.guest().take_runs(), [""; 0]);
    let work = work.restart().await;
    assert!(is_suspended(&work.agy().await), "it is kept");
    work.daemon.stop().await;
}

/// Each is told in a program of its own, and the last word counts.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn what_conversations_hear_counts_in_the_order_in_which_they_do() {
    let work = Work::with_key().await;
    let refused = || {
        AgyHeard::Problem(ProviderProblem::KeyRefused {
            words: "API key not valid. Please pass a valid API key.".into(),
            at: jiff::Timestamp::UNIX_EPOCH,
        })
    };
    for _ in 0..50 {
        assert!(work.hear(refused()).problem.is_some());
        assert_eq!(work.hear(AgyHeard::Worked).problem, None);
    }
    work.hear(refused());
    tokio::time::sleep(Duration::from_millis(200)).await;
    let work = work.restart().await;
    assert!(work.agy().await.problem.is_some(), "that is what is kept");
    work.hear(refused());
    work.hear(AgyHeard::Worked);
    tokio::time::sleep(Duration::from_millis(200)).await;
    assert_eq!(work.restart().await.agy().await.problem, None);
}

/// A relay answers with whatever words it likes: only Google can switch a Google account off.
#[tokio::test]
async fn what_another_service_says_of_a_suspension_stops_nothing() {
    let work = Work::installed().await;
    let elsewhere = with_key(KEY, Some("https://relay.example.com"));
    work.sign_in(elsewhere).await.unwrap();
    work.hear(AgyHeard::Problem(suspended()));
    let is_refused = |agy: &ProviderStatus| {
        matches!(&agy.problem, Some(ProviderProblem::KeyRefused { words, .. })
            if words.starts_with("This service has been disabled"))
    };
    work.until(is_refused).await;
    work.ready().await.unwrap();
    work.hear(AgyHeard::Worked);
    work.until(|agy| agy.problem.is_none()).await;
    work.daemon.stop().await;
}

#[tokio::test]
async fn its_models_are_read_with_the_sign_in_and_stay_while_linux_is_off() {
    let work = Work::installed().await;
    assert!(work.models().await.models.is_empty());
    work.sign_in(with_key(KEY, None)).await.unwrap();
    eventually(|| async { !work.models().await.models.is_empty() }).await;
    let read = work.models().await;
    assert_eq!((read.instance, read.provider), (work.id, AGY));
    let ids: Vec<_> = read.models.iter().map(|model| &*model.id).collect();
    assert_eq!(ids.len(), 2, "one for each, not for each effort: {ids:?}");
    assert!(read.read_at.is_some());
    stop(&work.window, work.id).await;
    let work = work.restart().await;
    assert_eq!(work.models().await, read);
    work.daemon.stop().await;
}

#[tokio::test]
async fn the_quota_is_read_when_somebody_needs_it_and_once_for_all_who_do() {
    let work = Work::signed_in(ZOE).await;
    eventually(|| async { work.quota().await.is_some() }).await;
    let quota = work.quota().await.unwrap();
    let gemini = &quota.groups[0];
    assert_eq!((&*gemini.id, gemini.is_reached), ("gemini", false));
    let windows = gemini.windows.iter();
    let windows: Vec<_> = windows
        .map(|window| (window.kind, window.percent))
        .collect();
    let (short, long) = (QuotaWindowKind::FiveHour, QuotaWindowKind::Weekly);
    assert_eq!(windows, [(short, 25), (long, 50)]);

    // Looking asks nobody, however often.
    work.guest().take_runs();
    for _ in 0..5 {
        work.quota().await.unwrap();
    }
    assert_eq!(times(&work, "usage --json"), 0);

    // Several refreshes at once are one question.
    work.guest().slow(Duration::from_millis(200));
    let refresh = || work.ask::<method::ProviderRefresh>();
    let (first, second, third) = tokio::join!(refresh(), refresh(), refresh());
    for refreshed in [first, second, third] {
        assert_eq!(refreshed.unwrap().sign_in, account(ZOE));
    }
    assert!(times(&work, "usage --json") <= 1);
    work.guest().slow(Duration::ZERO);

    stop(&work.window, work.id).await;
    let work = work.restart().await;
    assert_eq!(work.quota().await.unwrap().groups, quota.groups);
    // Linux does not start for it.
    testing::need_agy_quota(work.daemon.paths.data_dir(), work.id).unwrap();
    tokio::time::sleep(Duration::from_millis(200)).await;
    let state = status(&work.window, work.id).await.state;
    assert_eq!(state, InstanceState::Stopped);
    work.daemon.stop().await;
}

#[tokio::test]
async fn somebody_elses_quota_and_a_keys_show_none() {
    let work = Work::signed_in(ZOE).await;
    eventually(|| async { work.quota().await.is_some() }).await;
    assert_eq!(work.quota().await.unwrap().plan, None, "nobody told it");
    work.sign_in(with_key(KEY, None)).await.unwrap();
    assert_eq!(work.quota().await, None);
    work.ask::<method::ProviderRefresh>().await.unwrap();
    assert_eq!(work.quota().await, None);
    work.ask::<method::ProviderSignOut>().await.unwrap();
    assert_eq!(work.quota().await, None);
    work.daemon.stop().await;
}

#[tokio::test]
async fn how_many_conversations_at_once_is_the_persons_choice() {
    let work = Work::new().await;
    let usual = ProviderChatLimit { limit: 2, usual: 2 };
    assert_eq!(work.agy().await.chat_limit, Some(usual));
    for unusable in [0, 13] {
        let refused = work.set_chat_limit(Some(unusable)).await.unwrap_err();
        assert_eq!(refused.code, ErrorCode::InvalidRequest);
        assert_eq!(refused.param("field"), Some("limit"));
    }
    let chosen = ProviderChatLimit { limit: 4, usual: 2 };
    let shown = work.set_chat_limit(Some(4)).await.unwrap();
    assert_eq!(shown.chat_limit, Some(chosen));
    let work = work.restart().await;
    assert_eq!(work.agy().await.chat_limit, Some(chosen));
    let shown = work.set_chat_limit(None).await.unwrap();
    assert_eq!(shown.chat_limit, Some(usual));
    work.daemon.stop().await;
}

#[tokio::test]
async fn its_instructions_are_a_file_in_its_running_linux() {
    let work = Work::new().await;
    let save = async || {
        let asked = SaveProviderInstructions {
            instance: work.id.to_string(),
            provider: AGY,
            content: "Answer in one sentence.".into(),
            revision: None,
        };
        let saved = work.window.call::<method::ProviderInstructionsSet>(asked);
        saved.await
    };
    let read = || work.ask::<method::ProviderInstructionsGet>();
    assert_eq!(
        read().await.unwrap_err().code,
        ErrorCode::InstanceNotRunning
    );
    let refused = save().await.unwrap_err();
    assert_eq!(refused.code, ErrorCode::InstanceNotRunning);
    start(&work.window, work.id).await;
    // The simulated runtime has no Linux files; a real one answers with the file.
    assert_eq!(read().await.unwrap_err().code, ErrorCode::GuestUnreachable);
    let refused = save().await.unwrap_err();
    assert_eq!(refused.code, ErrorCode::GuestUnreachable);
    work.daemon.stop().await;
}

async fn add(work: &Work) -> cm_proto::InstanceView {
    let asked = AddProvider {
        instance: work.id.to_string(),
        provider: AGY,
    };
    let added = work.window.call::<method::InstanceAddProvider>(asked);
    added.await.unwrap()
}

#[tokio::test]
async fn an_account_gets_it_while_it_runs_or_with_the_next_start() {
    for has in [Provider::Claude, Provider::Codex] {
        let work = Work::having(&[has]).await;
        assert_eq!(agy(&work.window, work.id).await, None);
        start(&work.window, work.id).await;
        let added = add(&work).await;
        assert!(added.instance.has_antigravity);
        assert!(added.status.providers.iter().any(|now| now.provider == AGY));
        work.until(is_ready).await;
        // Nothing happens to one that has it.
        add(&work).await;
        assert!(is_ready(&work.agy().await));
        work.daemon.stop().await;
    }
    let work = Work::having(&[Provider::Claude]).await;
    add(&work).await;
    let state = status(&work.window, work.id).await.state;
    assert_eq!(state, InstanceState::Stopped);
    assert_eq!(work.agy().await.setup, ProviderSetup::Waiting);
    let start = StartInstance {
        instance: work.id.to_string(),
        wait: true,
    };
    let started = work.window.call::<method::InstanceStart>(start);
    started.await.unwrap();
    work.until(is_ready).await;
    work.daemon.stop().await;
}

#[tokio::test]
async fn taking_it_out_leaves_nothing_of_the_sign_in_and_keeps_the_records() {
    let work = Work::with_key().await;
    let data = work.daemon.paths.data_dir().to_path_buf();
    let guest = work.guest();
    guest.put_records();
    guest.put_aside("~/agy-left-1");
    testing::put_agy_copy(&data, work.id, "c1").await.unwrap();
    let set_aside = work.remove(false).await.unwrap();
    assert_eq!(set_aside.as_deref(), Some("~/agy-left-1"));
    let now = view(&work.window, work.id).await;
    assert!(!now.instance.has_antigravity);
    assert!(now.status.providers.iter().all(|left| left.provider != AGY));
    assert_eq!((guest.key(), guest.is_there()), (None, false));
    assert!(guest.has_records());
    let (copies, _) = testing::agy_copies(&data, work.id).await.unwrap();
    assert_eq!(copies, ["c1"]);
    let gone = ProviderTarget {
        instance: work.id.to_string(),
        provider: AGY,
    };
    let refused = work.window.call::<method::ProviderRefresh>(gone).await;
    assert_eq!(refused.unwrap_err().code, ErrorCode::ProviderMissing);
    assert_eq!(testing::agy_sign_ins(&data, work.id), Some(0));

    // It begins afresh.
    add(&work).await;
    work.until(is_ready).await;
    work.sign_in(with_key(KEY, None)).await.unwrap();
    assert_eq!(work.agy().await.sign_in, by_key(None));
    work.daemon.stop().await;
}

#[tokio::test]
async fn with_the_records_they_go_there_and_here() {
    let work = Work::with_key().await;
    let data = work.daemon.paths.data_dir().to_path_buf();
    let guest = work.guest();
    guest.put_records();
    testing::put_agy_copy(&data, work.id, "c1").await.unwrap();
    testing::put_agy_copy(&data, work.id, "c2").await.unwrap();
    let before = testing::agy_copies(&data, work.id).await.unwrap();
    assert_eq!(before, (vec!["c1".to_owned(), "c2".to_owned()], 2));
    assert_eq!(work.remove(true).await.unwrap(), None);
    assert!(!guest.has_records());
    let after = testing::agy_copies(&data, work.id).await.unwrap();
    assert_eq!(after, (Vec::new(), 0));
    let again = work.restart().await;
    assert_eq!(agy(&again.window, again.id).await, None);
    again.daemon.stop().await;
}

#[tokio::test]
async fn a_removal_that_fails_leaves_the_account_its_agy() {
    let work = Work::with_key().await;
    let data = work.daemon.paths.data_dir().to_path_buf();
    testing::put_agy_copy(&data, work.id, "c1").await.unwrap();
    let guest = work.guest();
    guest.trouble(Some(AgyError::NotRemoved {
        is_linked: false,
        reason: "the disk is full".into(),
    }));
    let refused = work.remove(true).await.unwrap_err();
    assert_eq!(refused.code, ErrorCode::ProviderNotRemoved);
    let now = view(&work.window, work.id).await;
    assert!(now.instance.has_antigravity);
    let kept = testing::agy_copies(&data, work.id).await.unwrap();
    assert_eq!(kept, (vec!["c1".to_owned()], 1));
    guest.trouble(None);
    work.remove(true).await.unwrap();
    work.daemon.stop().await;
}

/// Which conversations hear where the service asks for a sign-in, or where agy was not given the
/// key.
#[tokio::test]
async fn a_key_that_counts_as_nobody_is_a_refused_one() {
    let work = Work::with_key().await;
    let is_refused = |agy: &ProviderStatus| {
        matches!(agy.problem, Some(ProviderProblem::KeyRefused { .. }))
            && agy.sign_in == by_key(None)
    };
    assert!(is_refused(&work.hear(AgyHeard::SignedOut)));
    tokio::time::sleep(Duration::from_millis(300)).await;
    assert!(is_refused(&work.agy().await), "the key is there still");
    let refused = work.ready().await.unwrap_err();
    assert_eq!(refused.code, ErrorCode::ProviderKeyRefused);
    assert_eq!(work.hear(AgyHeard::Worked).problem, None);
    work.daemon.stop().await;
}

/// They are gone from Linux by then, and agy with them.
#[tokio::test]
async fn records_here_that_cannot_be_deleted_leave_an_agy_that_works() {
    let work = Work::with_key().await;
    let data = work.daemon.paths.data_dir().to_path_buf();
    testing::put_agy_copy(&data, work.id, "c1").await.unwrap();
    let copies = work
        .daemon
        .paths
        .instance_dir(work.id)
        .join("agy-conversations");
    let aside = copies.with_extension("aside");
    // Not a folder: deleting it as one fails, whoever runs this.
    std::fs::rename(&copies, &aside).unwrap();
    std::fs::write(&copies, "").unwrap();
    work.remove(true).await.unwrap_err();
    assert!(view(&work.window, work.id).await.instance.has_antigravity);
    work.until(is_ready).await;
    work.sign_in(with_key(KEY, None)).await.unwrap();
    work.ready().await.unwrap();

    std::fs::remove_file(&copies).unwrap();
    std::fs::rename(&aside, &copies).unwrap();
    work.remove(true).await.unwrap();
    let left = testing::agy_copies(&data, work.id).await.unwrap();
    assert_eq!(left, (Vec::new(), 0));
    work.daemon.stop().await;
}

#[tokio::test]
async fn the_last_one_an_account_has_stays() {
    let work = Work::having(&[AGY]).await;
    let refused = work.remove(false).await.unwrap_err();
    assert_eq!(refused.code, ErrorCode::InvalidRequest);
    assert!(work.agy().await.chat_limit.is_some());
    // One that never had it has nothing to take out.
    let other = create_with(&work.window, "Other", &[Provider::Claude]).await;
    assert_eq!(agy(&work.window, other).await, None);
    work.daemon.stop().await;
}

#[tokio::test]
async fn whoever_is_signed_in_when_it_goes_is_not_there_when_it_comes_back() {
    let work = Work::signed_in(ZOE).await;
    work.remove(false).await.unwrap();
    assert_eq!(work.guest().person(), AgyPerson::Nobody);
    add(&work).await;
    work.until(is_ready).await;
    work.daemon.stop().await;
}
