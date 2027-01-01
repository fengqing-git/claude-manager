//! Signing an account's agy in and out, against an in-process daemon with the simulated runtime,
//! whose agy answers in the official program's own words: with a key, on Google's page in the
//! account's own Google Chrome, and with the code that shows there; how each can go wrong, and
//! that nothing which lets anybody in is kept or told.
#![cfg(all(feature = "fake", unix))]
#![allow(clippy::unwrap_used)]

mod common;

use std::path::Path;
use std::time::Duration;

use cm_client::{DesktopEvent, DesktopTunnel, open_desktop_app};
use cm_daemon::auth::fake::FakeAccountServer;
use cm_daemon::testing::{self, AgyHeard, AgyPerson};
use cm_instance::AgyError;
use cm_model::Provider;
use cm_proto::{
    ApiError, DesktopApp, ErrorCode, InstanceState, ProviderProblem, ProviderSignIn,
    ProviderSignInKind, ProviderSignInStep, ProviderSignInWay, ProviderStatus, method,
};
use common::agy::{
    AGY, CODE, KEY, Work, ZOE, account, agy, by_key, is_waiting, signed_in_here, signed_out, step,
    with_key,
};
use common::codex::{create_with, pass, start, status, stop, target, window};
use common::{WAIT, eventually, fast_timing, membership, patience};

const BROWSER: ProviderSignInWay = ProviderSignInWay::Browser;
const WITH_CODE: ProviderSignInWay = ProviderSignInWay::Code;
const PAGE: &str = "https://accounts.example.com/o/oauth2/auth?client_id=made-up&state=let-me-in\
                    &redirect_uri=http%3A%2F%2Flocalhost%3A45727%2Fauth%2Fcallback";

async fn chrome(work: &Work) -> DesktopTunnel {
    let options = work.daemon.options();
    let opened = open_desktop_app(&options, &work.id.to_string(), DesktopApp::Chrome).await;
    opened.unwrap()
}

async fn next_page(chrome: &mut DesktopTunnel) -> String {
    let page = async {
        loop {
            let event = chrome.next_event().await.unwrap();
            if let DesktopEvent::OpenUri(page) | DesktopEvent::GuestUri(page) = event {
                return page;
            }
        }
    };
    tokio::time::timeout(WAIT, page).await.unwrap()
}

/// Why the sign-in under way fails.
async fn failure(work: &Work) -> ApiError {
    work.until(|agy| matches!(step(agy), Some(ProviderSignInStep::Failed { .. })))
        .await;
    match work.agy().await.signing_in.unwrap().step {
        ProviderSignInStep::Failed { error } => error,
        other => panic!("{other:?}"),
    }
}

fn is_signed_in(agy: &ProviderStatus) -> bool {
    agy.sign_in == signed_in_here(ZOE) && agy.signing_in.is_none()
}

fn is_saving_a_key(agy: &ProviderStatus) -> bool {
    let mut under_way = agy.signing_in.iter();
    under_way.any(|one| one.way == ProviderSignInKind::ApiKey)
}

fn key_refused() -> ProviderProblem {
    ProviderProblem::KeyRefused {
        words: "API key not valid. Please pass a valid API key.".into(),
        at: jiff::Timestamp::UNIX_EPOCH,
    }
}

fn broken_settings() -> AgyError {
    AgyError::Settings {
        path: "~/.gemini/antigravity-cli/settings.json".into(),
        problem: "line 3 column 5".into(),
    }
}

/// Every file below `folder` that holds one of `words`.
fn holding(folder: &Path, words: &[&str], found: &mut Vec<String>) {
    for entry in std::fs::read_dir(folder).into_iter().flatten().flatten() {
        let path = entry.path();
        let kind = entry.file_type().unwrap();
        if kind.is_dir() {
            holding(&path, words, found);
        } else if kind.is_file() {
            let held = std::fs::read(&path).unwrap_or_default();
            for word in words {
                if held.windows(word.len()).any(|part| part == word.as_bytes()) {
                    found.push(format!("{} holds {word}", path.display()));
                }
            }
        }
    }
}

#[tokio::test]
async fn a_key_is_kept_without_trying_it_and_linux_starts_for_it() {
    let work = Work::new().await;
    let shown = work.sign_in(with_key(KEY, None)).await.unwrap();
    assert_eq!(shown.sign_in, by_key(None));
    assert_eq!(work.guest().key().as_deref(), Some(KEY));
    let state = status(&work.window, work.id).await.state;
    assert_eq!(state, InstanceState::Running);
    assert_eq!(work.sign_ins(), 1);
    work.ready().await.unwrap();
    assert_eq!(work.quota().await, None, "a key has none");
    work.daemon.stop().await;
}

#[tokio::test]
async fn a_key_for_another_service_shows_where_it_goes() {
    let work = Work::installed().await;
    for (url, host) in [
        ("https://api.example.com/v1/", "api.example.com"),
        ("https://api.example.com:8443", "api.example.com:8443"),
        ("http://localhost:4141/", "localhost:4141"),
    ] {
        let shown = work.sign_in(with_key(KEY, Some(url))).await.unwrap();
        assert_eq!(shown.sign_in, by_key(Some(host)), "{url}");
        // A look later says the same.
        work.ask::<method::ProviderRefresh>().await.unwrap();
        assert_eq!(work.agy().await.sign_in, by_key(Some(host)), "{url}");
    }
    for (key, url, field) in [
        ("two words", None, "key"),
        ("", None, "key"),
        (KEY, Some("http://example.com"), "baseUrl"),
    ] {
        let refused = work.sign_in(with_key(key, url)).await.unwrap_err();
        assert_eq!(refused.code, ErrorCode::InvalidRequest);
        assert_eq!(refused.param("field"), Some(field));
    }
    work.daemon.stop().await;
}

#[tokio::test]
async fn a_refused_key_shows_until_another_one_is_there() {
    let work = Work::with_key().await;
    work.hear(AgyHeard::Problem(key_refused()));
    work.until(|agy| agy.problem.is_some()).await;
    let refused = work.ready().await.unwrap_err();
    assert_eq!(refused.code, ErrorCode::ProviderKeyRefused);
    assert_eq!(refused.param("account"), Some("claude1"));

    // It is there still when the daemon starts again.
    let work = work.restart().await;
    assert_eq!(work.agy().await.problem, Some(key_refused()));
    assert_eq!(work.agy().await.sign_in, by_key(None));

    let shown = work.sign_in(with_key("made-up-other-key", None)).await;
    assert_eq!(shown.unwrap().problem, None);
    assert_eq!(work.guest().key().as_deref(), Some("made-up-other-key"));
    work.ready().await.unwrap();
    work.daemon.stop().await;
}

#[tokio::test]
async fn googles_page_opens_in_the_accounts_own_chrome() {
    let work = Work::new().await;
    let begun = work.sign_in(BROWSER).await.unwrap();
    let signing_in = begun.signing_in.unwrap();
    assert_eq!(signing_in.way, ProviderSignInKind::Browser);
    let starting = ProviderSignInStep::Starting {
        is_preparing_browser: false,
    };
    assert_eq!(signing_in.step, starting);
    work.until(is_waiting).await;
    let data = work.daemon.paths.data_dir();
    assert_eq!(testing::has_chrome(data, work.id), Some(true));

    let mut chrome = chrome(&work).await;
    assert_eq!(next_page(&mut chrome).await, PAGE);
    // The program asks Linux's browser for the same one, which opens no second time.
    for asked in [PAGE, "https://example.com/another"] {
        testing::browse_from_linux(data, work.id, asked).unwrap();
    }
    assert_eq!(next_page(&mut chrome).await, "https://example.com/another");
    // Shown once more for whoever closed it.
    work.ask::<method::ProviderOpenSignInPage>().await.unwrap();
    assert_eq!(next_page(&mut chrome).await, PAGE);
    drop(chrome);

    assert!(work.guest().sign_in(ZOE));
    work.until(is_signed_in).await;
    let gone = work.ask::<method::ProviderOpenSignInPage>().await;
    assert_eq!(gone.unwrap_err().code, ErrorCode::NotFound);
    eventually(|| async { work.guest().logins() == 0 }).await;
    work.ready().await.unwrap();
    work.daemon.stop().await;
}

/// Its program takes a moment to end, and may ask for the page just then.
#[tokio::test]
async fn googles_page_does_not_open_any_more_once_it_is_given_up() {
    let work = Work::new().await;
    work.await_person(BROWSER).await;
    let mut chrome = chrome(&work).await;
    assert_eq!(next_page(&mut chrome).await, PAGE);
    work.guest().slow(Duration::from_millis(600));
    work.ask::<method::ProviderCancelSignIn>().await.unwrap();
    assert_eq!(work.guest().logins(), 1, "it is there still");
    for asked in [PAGE, "https://example.com/another"] {
        testing::browse_from_linux(work.daemon.paths.data_dir(), work.id, asked).unwrap();
    }
    assert_eq!(next_page(&mut chrome).await, "https://example.com/another");
    drop(chrome);
    work.daemon.stop().await;
}

/// It may be agy's own, until that one is known.
#[tokio::test]
async fn googles_page_for_another_program_opens_all_the_same() {
    const ANOTHERS: &str = "https://accounts.google.com/o/oauth2/auth?client_id=made-up";
    let work = Work::new().await;
    work.await_person(BROWSER).await;
    let mut chrome = chrome(&work).await;
    assert_eq!(next_page(&mut chrome).await, PAGE);
    work.ask::<method::ProviderCancelSignIn>().await.unwrap();
    eventually(|| async { work.guest().logins() == 0 }).await;

    work.guest().slow(Duration::from_millis(600));
    work.sign_in(BROWSER).await.unwrap();
    eventually(|| async { work.guest().logins() == 1 }).await;
    testing::browse_from_linux(work.daemon.paths.data_dir(), work.id, ANOTHERS).unwrap();
    assert!(!is_waiting(&work.agy().await), "it has no page yet");
    let mut pages = [next_page(&mut chrome).await, next_page(&mut chrome).await];
    pages.sort();
    assert_eq!(pages, [PAGE, ANOTHERS]);
    drop(chrome);
    work.daemon.stop().await;
}

#[tokio::test]
async fn the_code_that_shows_there_is_brought_back() {
    let work = Work::new().await;
    // Nobody waits for one yet.
    let shown = work.submit(CODE).await.unwrap();
    assert_eq!(shown.signing_in, None);
    work.await_person(WITH_CODE).await;
    for unusable in ["", "  ", "two words", "a\nb"] {
        let refused = work.submit(unusable).await.unwrap_err();
        assert_eq!(refused.code, ErrorCode::InvalidRequest);
        assert_eq!(refused.param("field"), Some("code"));
    }
    assert!(is_waiting(&work.agy().await), "it can still be brought");
    work.submit(&format!("  {CODE}\n")).await.unwrap();
    work.until(is_signed_in).await;

    // A wrong one is this attempt's last, and so is what the page of an earlier one shows.
    for wrong in [
        "4/of-another-sign-in",
        "https://antigravity.example.com/oauth-callback?code=4/of-another-sign-in&state=older",
    ] {
        work.await_person(WITH_CODE).await;
        work.submit(wrong).await.unwrap();
        let error = failure(&work).await;
        assert_eq!(error.code, ErrorCode::ProviderSignInFailed);
        assert_eq!(error.param("reason"), Some("code"), "{error:?}");
        assert!(!format!("{error:?}").contains("4/of-another-sign-in"));
        let shown = work.agy().await;
        assert_eq!(shown.sign_in, signed_in_here(ZOE), "as before");
        assert_eq!(shown.problem, None);
        // Its page is no use any more, and nothing of it is left once the next one begins.
        let page = work.ask::<method::ProviderOpenSignInPage>().await;
        assert_eq!(page.unwrap_err().code, ErrorCode::NotFound);
        assert_eq!(work.guest().logins(), 0);
    }
    work.await_person(WITH_CODE).await;
    work.submit(CODE).await.unwrap();
    work.until(is_signed_in).await;
    work.daemon.stop().await;
}

/// The official program goes over to a code by itself, which the person learns of.
#[tokio::test]
async fn without_a_screen_the_code_is_asked_for_instead() {
    let work = Work::new().await;
    work.guest().take_screen();
    let begun = work.sign_in(BROWSER).await.unwrap().signing_in.unwrap();
    assert_eq!(begun.way, ProviderSignInKind::Browser);
    work.until(is_waiting).await;
    let now = work.agy().await.signing_in.unwrap();
    assert_eq!(now.way, ProviderSignInKind::Code);
    assert_eq!(now.started_at, begun.started_at, "it is the same one");
    work.ask::<method::ProviderOpenSignInPage>().await.unwrap();
    assert!(!work.guest().sign_in(ZOE), "the page does not come back");
    work.submit(CODE).await.unwrap();
    work.until(is_signed_in).await;
    work.daemon.stop().await;
}

/// Google took the person at their word, and then did not answer the program in time.
#[tokio::test]
async fn one_that_google_answers_too_late_is_told_apart_and_tried_again() {
    let work = Work::with_key().await;
    work.await_person(BROWSER).await;
    let words = "Post \"https://cloudcode.example.com/v1internal:loadCodeAssist\": context \
                 deadline exceeded";
    assert!(work.guest().fail_sign_in(words));
    let error = failure(&work).await;
    assert_eq!(error.code, ErrorCode::ProviderSignInFailed);
    assert_eq!(error.param("reason"), Some("slow"));
    let shown = work.agy().await;
    assert_eq!((shown.sign_in, shown.problem), (by_key(None), None));
    work.await_person(BROWSER).await;
    assert!(work.guest().sign_in(ZOE));
    work.until(is_signed_in).await;
    work.daemon.stop().await;
}

/// Nobody is signed in then, so it is no trouble of the key that is still there.
#[tokio::test]
async fn whoever_is_switched_off_learns_so_as_they_sign_in() {
    let work = Work::with_key().await;
    work.await_person(BROWSER).await;
    let words = "Eligibility check failed: PERMISSION_DENIED (code 403): This service has been \
                 disabled in this account for violation of Terms of Service. Please submit an \
                 appeal to continue using this product.";
    assert!(work.guest().fail_sign_in(words));
    let error = failure(&work).await;
    assert_eq!(error.code, ErrorCode::ProviderSuspended);
    assert_eq!(error.param("detail"), Some(words));
    assert_eq!(error.param("page"), None, "Google names none");
    let shown = work.agy().await;
    assert_eq!((shown.sign_in, shown.problem), (by_key(None), None));
    work.ready().await.unwrap();
    work.daemon.stop().await;
}

#[tokio::test]
async fn one_that_google_refuses_says_why_and_leaves_what_there_was() {
    let work = Work::with_key().await;
    work.await_person(BROWSER).await;
    let words = "token exchange failed: Post \"https://oauth2.example.com/token?code=SECRET\"";
    assert!(work.guest().fail_sign_in(words));
    let error = failure(&work).await;
    assert_eq!(error.code, ErrorCode::ProviderSignInFailed);
    assert_eq!(error.param("account"), Some("claude1"));
    assert_eq!(error.param("provider"), Some("Antigravity"));
    assert!(!format!("{error:?}").contains("SECRET"), "{error:?}");
    // The key is still what agy goes by.
    assert_eq!(work.agy().await.sign_in, by_key(None));
    assert_eq!(work.guest().key().as_deref(), Some(KEY));
    work.ready().await.unwrap();
    work.daemon.stop().await;
}

#[tokio::test]
async fn whoever_changes_the_way_has_only_the_new_one_left() {
    let work = Work::with_key().await;
    work.await_person(BROWSER).await;
    assert!(
        work.guest().key().is_some(),
        "not before the new one is there"
    );
    assert!(work.guest().sign_in(ZOE));
    work.until(is_signed_in).await;
    eventually(|| async { work.quota().await.is_some() }).await;
    let plan = work.quota().await.unwrap().plan;
    assert_eq!(plan.as_deref(), Some("Antigravity Starter Quota"));
    let guest = work.guest();
    assert_eq!((guest.key(), guest.wants_key()), (None, false));

    work.sign_in(with_key(KEY, None)).await.unwrap();
    assert_eq!(work.agy().await.sign_in, by_key(None));
    assert_eq!(guest.person(), AgyPerson::Nobody);
    work.daemon.stop().await;
}

#[tokio::test]
async fn settings_that_name_a_key_which_is_gone_do_not_hide_the_account() {
    // As in an account that came from a copy.
    let work = Work::installed().await;
    work.guest().want_key();
    work.await_person(BROWSER).await;
    assert!(work.guest().sign_in(ZOE));
    work.until(is_signed_in).await;
    assert!(!work.guest().wants_key());
    work.ask::<method::ProviderRefresh>().await.unwrap();
    assert_eq!(work.agy().await.sign_in, signed_in_here(ZOE));
    work.ready().await.unwrap();
    work.daemon.stop().await;
}

#[tokio::test]
async fn one_given_up_leaves_nothing_and_its_program_ends() {
    let work = Work::new().await;
    // With none under way, too.
    work.ask::<method::ProviderCancelSignIn>().await.unwrap();
    for way in [BROWSER, WITH_CODE] {
        work.await_person(way).await;
        assert_eq!(work.guest().logins(), 1);
        work.ask::<method::ProviderCancelSignIn>().await.unwrap();
        assert_eq!(work.agy().await.signing_in, None);
        eventually(|| async { work.guest().logins() == 0 }).await;
        assert!(!work.guest().sign_in(ZOE), "nobody can finish it any more");
        assert_eq!(work.agy().await.sign_in, signed_out());
    }
    // Given up while it still starts, and tried again at once.
    for _ in 0..3 {
        work.sign_in(BROWSER).await.unwrap();
        work.ask::<method::ProviderCancelSignIn>().await.unwrap();
    }
    work.await_person(BROWSER).await;
    assert_eq!(work.guest().logins(), 1);
    assert!(work.guest().sign_in(ZOE));
    work.until(is_signed_in).await;
    work.daemon.stop().await;
}

#[tokio::test]
async fn two_windows_that_press_at_once_have_one_sign_in() {
    let work = Work::installed().await;
    let other = window(&work.daemon).await;
    let begin = async |window: &cm_client::Client| {
        let asked = cm_proto::SignInToProvider {
            instance: work.id.to_string(),
            provider: AGY,
            way: BROWSER,
        };
        window.call::<method::ProviderSignInStart>(asked).await
    };
    let (first, second) = tokio::join!(begin(&work.window), begin(&other));
    let started = [first, second].map(|begun| begun.unwrap().signing_in.unwrap().started_at);
    assert_ne!(started[0], started[1]);
    let last = started[0].max(started[1]);
    work.until(is_waiting).await;
    let shown = work.agy().await.signing_in.unwrap();
    assert_eq!(shown.started_at, last, "the later one took its place");
    eventually(|| async { work.guest().logins() == 1 }).await;
    assert_eq!(agy(&other, work.id).await, agy(&work.window, work.id).await);
    assert!(work.guest().sign_in(ZOE));
    work.until(is_signed_in).await;
    assert_eq!(work.sign_ins(), 1);
    work.daemon.stop().await;
}

/// Linux starts for the key, and meanwhile somebody goes for Google's page after all.
#[tokio::test]
async fn what_is_pressed_while_a_key_is_on_its_way_shows_and_has_the_last_word() {
    for way in [BROWSER, WITH_CODE] {
        let work = Work::new().await;
        let other = window(&work.daemon).await;
        let later = async {
            work.until(is_saving_a_key).await;
            // Nothing takes that back, and every window sees that it goes on.
            work.ask::<method::ProviderCancelSignIn>().await.unwrap();
            assert!(is_saving_a_key(&agy(&other, work.id).await.unwrap()));
            work.sign_in(way.clone()).await.unwrap();
        };
        let asked = cm_proto::SignInToProvider {
            instance: work.id.to_string(),
            provider: AGY,
            way: with_key(KEY, None),
        };
        let saved = other.call::<method::ProviderSignInStart>(asked);
        let (saved, ()) = tokio::join!(saved, later);
        assert_eq!(saved.unwrap().sign_in, by_key(None));
        work.until(is_waiting).await;
        assert_eq!(work.guest().logins(), 1);
        if matches!(way, ProviderSignInWay::Browser) {
            assert!(work.guest().sign_in(ZOE));
        } else {
            work.submit(CODE).await.unwrap();
        }
        work.until(is_signed_in).await;
        assert_eq!(work.guest().key(), None);
        work.daemon.stop().await;
    }
}

/// agy keeps it whoever signs in, and nobody knows when it writes the next one's.
#[tokio::test]
async fn nobody_works_in_the_google_project_of_whoever_was_signed_in_before() {
    let (theirs, other) = ("made-up-project", "their-own-one");
    let work = Work::signed_in(ZOE).await;
    let guest = work.guest();
    for (email, meanwhile, left) in [
        // It stays with whoever signs in once more.
        (ZOE, None, Some(theirs)),
        // A conversation of theirs may write it once more.
        ("ann@example.com", Some(theirs), None),
        (ZOE, None, None),
        ("ann@example.com", Some(other), Some(other)),
    ] {
        guest.set_project(theirs);
        work.await_person(BROWSER).await;
        assert_eq!(
            guest.project().as_deref(),
            Some(theirs),
            "nobody signed in yet"
        );
        if let Some(meanwhile) = meanwhile {
            guest.set_project(meanwhile);
        }
        assert!(guest.sign_in(email));
        work.until(|agy| agy.signing_in.is_none()).await;
        assert_eq!(work.agy().await.sign_in, signed_in_here(email));
        assert_eq!(guest.project().as_deref(), left, "{email}");
    }
    work.await_person(BROWSER).await;
    work.ask::<method::ProviderCancelSignIn>().await.unwrap();
    eventually(|| async { guest.logins() == 0 }).await;
    assert_eq!(guest.project().as_deref(), Some(other), "ann has it still");
    work.ask::<method::ProviderSignOut>().await.unwrap();
    assert_eq!(guest.project(), None);
    work.daemon.stop().await;
}

/// The other way round, at the same moment as somebody signs out.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn one_that_begins_as_somebody_signs_out_shows_while_it_goes_on() {
    let work = Work::installed().await;
    // Its Chrome is there from now on, so each of them begins at once.
    work.await_person(BROWSER).await;
    for round in 0..15_u64 {
        let later = async {
            tokio::time::sleep(Duration::from_millis(round % 5)).await;
            work.sign_in(BROWSER).await.unwrap();
        };
        let out = tokio::time::timeout(patience(), work.ask::<method::ProviderSignOut>());
        let (out, ()) = tokio::join!(out, later);
        out.expect("it waits for nobody at Google's page").unwrap();
        // Whichever was heard first.
        work.until(|agy| agy.signing_in.is_none() || is_waiting(agy))
            .await;
        tokio::time::sleep(Duration::from_millis(100)).await;
        let is_shown = work.agy().await.signing_in.is_some();
        assert_eq!(is_shown, work.guest().logins() == 1, "round {round}");
        work.ask::<method::ProviderCancelSignIn>().await.unwrap();
        eventually(|| async { work.guest().logins() == 0 }).await;
    }
    work.daemon.stop().await;
}

/// Whoever begins and whoever gives up press at the same moment: what shows is what goes on.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn whoever_is_first_nothing_shows_that_does_not_go_on() {
    let work = Work::installed().await;
    let other = window(&work.daemon).await;
    let asked = || cm_proto::ProviderTarget {
        instance: work.id.to_string(),
        provider: AGY,
    };
    for _ in 0..25 {
        let cancel = other.call::<method::ProviderCancelSignIn>(asked());
        let (begun, given_up) = tokio::join!(work.sign_in(BROWSER), cancel);
        begun.unwrap();
        given_up.unwrap();
        work.until(|agy| agy.signing_in.is_none() || is_waiting(agy))
            .await;
        work.ask::<method::ProviderCancelSignIn>().await.unwrap();
        assert_eq!(work.agy().await.signing_in, None);
    }
    work.daemon.stop().await;
}

/// Between beginning and showing somebody may press once more.
#[tokio::test]
async fn one_that_is_over_before_it_shows_never_shows() {
    let work = Work::installed().await;
    let data = work.daemon.paths.data_dir().to_path_buf();
    let begun = work.sign_in(BROWSER).await.unwrap().signing_in.unwrap();
    let show = || testing::show_agy_sign_in_begun(&data, work.id, begun.started_at, begun.way);
    work.ask::<method::ProviderCancelSignIn>().await.unwrap();
    show().await.unwrap().unwrap();
    assert_eq!(work.agy().await.signing_in, None, "it was given up");

    work.await_person(WITH_CODE).await;
    let next = work.agy().await.signing_in;
    show().await.unwrap().unwrap();
    assert_eq!(work.agy().await.signing_in, next, "another took its place");
    work.daemon.stop().await;
}

#[tokio::test]
async fn the_next_one_waits_until_the_program_of_the_one_before_is_gone() {
    let work = Work::installed().await;
    let guest = work.guest();
    guest.slow(Duration::from_millis(300));
    work.await_person(BROWSER).await;
    for way in [WITH_CODE, BROWSER] {
        work.sign_in(way).await.unwrap();
        assert!(!is_waiting(&work.agy().await));
        work.until(is_waiting).await;
        assert_eq!(guest.logins(), 1);
    }
    // Nor could it sign somebody in after a key is there, or after a sign-out.
    work.sign_in(with_key(KEY, None)).await.unwrap();
    assert_eq!(guest.logins(), 0);
    work.await_person(BROWSER).await;
    work.ask::<method::ProviderSignOut>().await.unwrap();
    assert_eq!((guest.logins(), guest.most_logins()), (0, 1));
    work.daemon.stop().await;
}

#[tokio::test]
async fn a_key_saved_while_somebody_is_at_the_page_ends_that() {
    let work = Work::installed().await;
    work.await_person(BROWSER).await;
    let shown = work.sign_in(with_key(KEY, None)).await.unwrap();
    assert_eq!((shown.sign_in, shown.signing_in), (by_key(None), None));
    eventually(|| async { work.guest().logins() == 0 }).await;
    assert!(!work.guest().sign_in(ZOE));
    assert_eq!(work.guest().key().as_deref(), Some(KEY));
    work.daemon.stop().await;
}

#[tokio::test]
async fn one_that_nobody_finishes_ends_after_ten_minutes() {
    let work = Work::installed().await;
    for way in [BROWSER, WITH_CODE] {
        work.await_person(way).await;
        pass(9).await;
        assert!(is_waiting(&work.agy().await));
        pass(2).await;
        let error = failure(&work).await;
        assert_eq!(error.code, ErrorCode::ProviderSignInTimedOut);
        eventually(|| async { work.guest().logins() == 0 }).await;
    }
    work.daemon.stop().await;
}

/// Whoever was in time is not told that they were not.
#[tokio::test]
async fn a_code_brought_in_the_last_minute_is_still_looked_at() {
    let work = Work::installed().await;
    work.await_person(WITH_CODE).await;
    pass(9).await;
    work.guest().slow(Duration::from_secs(90));
    work.submit(CODE).await.unwrap();
    pass(1).await;
    let checking = work.agy().await;
    assert_eq!(step(&checking), Some(&ProviderSignInStep::Checking));
    work.guest().slow(Duration::ZERO);
    tokio::time::pause();
    tokio::time::advance(Duration::from_secs(40)).await;
    tokio::time::resume();
    work.until(is_signed_in).await;
    work.daemon.stop().await;
}

#[tokio::test]
async fn linux_or_the_daemon_that_stops_ends_it_without_a_failure() {
    let work = Work::new().await;
    work.await_person(BROWSER).await;
    stop(&work.window, work.id).await;
    work.until(|agy| agy.signing_in.is_none()).await;
    start(&work.window, work.id).await;
    assert_eq!(work.agy().await.signing_in, None);

    work.await_person(WITH_CODE).await;
    let work = work.restart().await;
    let shown = work.agy().await;
    assert_eq!((shown.signing_in, shown.sign_in), (None, signed_out()));
    work.daemon.stop().await;
}

#[tokio::test]
async fn a_chrome_that_cannot_be_installed_says_so_and_is_tried_again() {
    let work = Work::new().await;
    let data = work.daemon.paths.data_dir().to_path_buf();
    testing::break_chrome(&data, work.id, true).unwrap();
    work.sign_in(BROWSER).await.unwrap();
    let error = failure(&work).await;
    assert_eq!(error.code, ErrorCode::DesktopInstallFailed);
    assert_eq!(error.param("app"), Some("chrome"));
    testing::break_chrome(&data, work.id, false).unwrap();
    work.await_person(BROWSER).await;
    work.daemon.stop().await;
}

#[tokio::test]
async fn settings_nobody_can_read_are_named_and_nothing_is_changed() {
    let work = Work::with_key().await;
    let guest = work.guest();
    guest.trouble(Some(broken_settings()));
    let other = with_key("made-up-other-key", None);
    let refused = work.sign_in(other).await.unwrap_err();
    assert_eq!(refused.code, ErrorCode::ProviderSettingsBroken);
    assert_eq!(guest.key().as_deref(), Some(KEY), "as before");
    let broken = |agy: &ProviderStatus| {
        matches!(&agy.problem, Some(ProviderProblem::SettingsBroken { file, .. })
            if file.ends_with("settings.json"))
    };
    let shown = work.agy().await;
    assert!(broken(&shown), "{shown:?}");
    assert_eq!(shown.sign_in, by_key(None));
    let refused = work.ready().await.unwrap_err();
    assert_eq!(refused.code, ErrorCode::ProviderSettingsBroken);
    work.sign_in(BROWSER).await.unwrap();
    let error = failure(&work).await;
    assert_eq!(error.code, ErrorCode::ProviderSettingsBroken);
    assert_eq!(guest.logins(), 0);

    // The person mended it, and nothing has to be pressed.
    guest.trouble(None);
    work.ready().await.unwrap();
    assert_eq!(work.agy().await.problem, None);
    work.daemon.stop().await;
}

/// The key goes first, so what is still there has to be looked at.
#[tokio::test]
async fn a_key_that_went_although_the_settings_broke_does_not_show_any_more() {
    let work = Work::with_key().await;
    work.await_person(BROWSER).await;
    let guest = work.guest();
    guest.trouble(Some(broken_settings()));
    assert!(guest.sign_in(ZOE));
    let error = failure(&work).await;
    assert_eq!(error.code, ErrorCode::ProviderSettingsBroken);
    assert_eq!(guest.key(), None);
    work.until(|agy| agy.sign_in == signed_out()).await;
    assert!(work.agy().await.problem.is_some());

    guest.trouble(None);
    work.await_person(BROWSER).await;
    assert!(guest.sign_in(ZOE));
    work.until(is_signed_in).await;
    work.daemon.stop().await;
}

#[tokio::test]
async fn signing_out_clears_both_and_needs_linux() {
    let work = Work::new().await;
    let refused = work.ask::<method::ProviderSignOut>().await.unwrap_err();
    assert_eq!(refused.code, ErrorCode::InstanceNotRunning);

    work.sign_in(with_key(KEY, None)).await.unwrap();
    let guest = work.guest();
    guest.set_person(AgyPerson::Account(ZOE.into()));
    let shown = work.ask::<method::ProviderSignOut>().await.unwrap();
    assert_eq!(shown.sign_in, signed_out());
    assert_eq!((guest.key(), guest.wants_key()), (None, false));
    assert_eq!(guest.person(), AgyPerson::Nobody);
    let refused = work.ready().await.unwrap_err();
    assert_eq!(refused.code, ErrorCode::ProviderSignedOut);
    assert_eq!(work.sign_ins(), 2);

    // While somebody is at the page, too.
    work.await_person(BROWSER).await;
    let shown = work.ask::<method::ProviderSignOut>().await.unwrap();
    assert_eq!((shown.sign_in, shown.signing_in), (signed_out(), None));
    eventually(|| async { guest.logins() == 0 }).await;
    work.daemon.stop().await;
}

#[tokio::test]
async fn what_somebody_did_in_a_terminal_shows_with_the_next_look() {
    let work = Work::installed().await;
    work.guest().set_person(AgyPerson::Account(ZOE.into()));
    let shown = work.ask::<method::ProviderRefresh>().await.unwrap();
    assert_eq!(shown.sign_in, account(ZOE));
    assert!(work.quota().await.is_some(), "it is there by then");
    // A conversation needs no button for it.
    work.ask::<method::ProviderSignOut>().await.unwrap();
    work.guest().set_person(AgyPerson::Account(ZOE.into()));
    work.ready().await.unwrap();
    assert_eq!(work.agy().await.sign_in, account(ZOE));
    work.daemon.stop().await;
}

#[tokio::test]
async fn one_that_google_ended_says_so_until_somebody_signs_in() {
    let work = Work::signed_in(ZOE).await;
    work.guest().set_person(AgyPerson::Ended);
    work.hear(AgyHeard::SignedOut);
    let ended = ProviderSignIn::Ended {
        email: Some(ZOE.into()),
    };
    work.until(|agy| agy.sign_in == ended).await;
    assert_eq!(work.quota().await, None);
    let refused = work.ready().await.unwrap_err();
    assert_eq!(refused.code, ErrorCode::ProviderSignedOut);
    let work = work.restart().await;
    assert_eq!(work.agy().await.sign_in, ended);
    work.await_person(BROWSER).await;
    assert_eq!(work.agy().await.sign_in, ended, "until somebody has");
    assert!(work.guest().sign_in(ZOE));
    work.until(is_signed_in).await;
    work.daemon.stop().await;
}

#[tokio::test]
async fn nothing_that_lets_anybody_in_is_kept_or_told() {
    let work = Work::new().await;
    let address = "https://api.example.com/made-up-path";
    work.sign_in(with_key(KEY, Some(address))).await.unwrap();
    work.hear(AgyHeard::Problem(key_refused()));
    work.until(|agy| agy.problem.is_some()).await;
    let mut told = format!("{:?}", work.agy().await);
    work.await_person(WITH_CODE).await;
    told += &format!("{:?}", work.agy().await);
    work.submit(CODE).await.unwrap();
    work.until(is_signed_in).await;
    told += &serde_json::to_string(&work.agy().await).unwrap();
    told += &work.guest().take_runs().join("\n");
    let secrets = [
        KEY,
        CODE,
        "let-me-in",
        "accounts.example.com",
        "made-up-path",
    ];
    for secret in secrets {
        assert!(!told.contains(secret), "{secret} in {told}");
    }
    let dir = work.daemon.stop().await;
    let mut found = Vec::new();
    holding(dir.path(), &secrets, &mut found);
    assert_eq!(found, [""; 0]);
    // The search finds what is there: who signed in is kept, and what is written now.
    holding(dir.path(), &[ZOE], &mut found);
    assert!(!found.is_empty());
    found.clear();
    std::fs::write(dir.path().join("leak"), format!("key={KEY}")).unwrap();
    holding(dir.path(), &secrets, &mut found);
    assert_eq!(found.len(), 1);
}

#[tokio::test]
async fn an_account_with_agy_alone_signs_in_like_any_other() {
    let work = Work::having(&[AGY]).await;
    work.sign_in(with_key(KEY, None)).await.unwrap();
    work.ready().await.unwrap();
    let without = create_with(&work.window, "Other", &[Provider::Claude]).await;
    assert_eq!(agy(&work.window, without).await, None);
    let asked = cm_proto::ProviderTarget {
        instance: without.to_string(),
        provider: AGY,
    };
    let refused = work.window.call::<method::ProviderRefresh>(asked).await;
    assert_eq!(refused.unwrap_err().code, ErrorCode::ProviderMissing);
    work.daemon.stop().await;
}

/// While nobody is signed in to Claude Manager no Linux starts.
#[tokio::test]
async fn whoever_may_not_start_it_learns_so_at_once() {
    let Work { daemon, window, id } = Work::new().await;
    drop(window);
    let dir = daemon.stop().await;
    let server = FakeAccountServer::start().await;
    let daemon = membership::daemon_in(dir, &server, fast_timing()).await;
    let window = common::codex::window(&daemon).await;
    let work = Work { daemon, window, id };
    for way in [with_key(KEY, None), BROWSER, WITH_CODE] {
        let refused = work.sign_in(way).await.unwrap_err();
        assert_eq!(refused.code, ErrorCode::AuthRequired);
        assert_eq!(work.agy().await.signing_in, None);
    }
    let account = work.window.call::<method::InstanceGet>(target(id)).await;
    assert_eq!(account.unwrap().status.state, InstanceState::Stopped);
    work.daemon.stop().await;
}
