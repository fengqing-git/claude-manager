//! What is known of an account's agy, and what changes it.

use cm_proto::{ProviderSignInKind, QuotaWindowKind};
use jiff::Timestamp;

use super::*;

const VERSION: &str = "1.6.6";

fn ready() -> AgyInstall {
    AgyInstall::Ready {
        version: VERSION.into(),
    }
}

fn account(email: Option<&str>) -> ProviderSignIn {
    ProviderSignIn::Account {
        email: email.map(str::to_owned),
        plan: None,
    }
}

fn zoe() -> ProviderSignIn {
    account(Some("zoe@example.com"))
}

fn starter() -> ProviderSignIn {
    ProviderSignIn::Account {
        email: Some("zoe@example.com".into()),
        plan: Some("Antigravity Starter Quota".into()),
    }
}

fn ended() -> ProviderSignIn {
    ProviderSignIn::Ended {
        email: Some("zoe@example.com".into()),
    }
}

fn key(host: Option<&str>) -> ProviderSignIn {
    ProviderSignIn::ApiKey {
        host: host.map(str::to_owned),
    }
}

fn suspended() -> ProviderProblem {
    ProviderProblem::Suspended {
        words: "This service has been disabled in this account.".into(),
        appeal_page: Some("https://support.example.com/appeal".into()),
        at: Timestamp::UNIX_EPOCH,
    }
}

fn key_refused() -> ProviderProblem {
    ProviderProblem::KeyRefused {
        words: "API key not valid. Please pass a valid API key.".into(),
        at: Timestamp::UNIX_EPOCH,
    }
}

fn settings_broken() -> Result<(), ApiError> {
    Err(ApiError::new(ErrorCode::ProviderSettingsBroken, "broken")
        .with_param("file", "~/.gemini/antigravity-cli/settings.json")
        .with_param("detail", "line 3"))
}

fn quota() -> ProviderQuota {
    ProviderQuota {
        provider: AGY,
        groups: vec![cm_proto::ProviderQuotaGroup {
            id: "gemini".into(),
            name: None,
            windows: vec![cm_proto::ProviderQuotaWindow {
                kind: QuotaWindowKind::Weekly,
                percent: 44,
                resets_at: None,
                minutes: None,
            }],
            is_reached: false,
        }],
        plan: None,
        read_at: None,
    }
}

fn signing_in(step: ProviderSignInStep) -> ProviderSigningIn {
    ProviderSigningIn {
        way: ProviderSignInKind::Browser,
        step,
        started_at: Timestamp::UNIX_EPOCH,
    }
}

fn failed() -> ProviderSigningIn {
    let error = ApiError::new(ErrorCode::ProviderSignInFailed, "no");
    signing_in(ProviderSignInStep::Failed { error })
}

/// Signed in as `sign_in`, with all that can be known.
fn known(sign_in: ProviderSignIn) -> Known {
    let mut known = Known::default();
    known.take_install(&ready(), "claude1");
    known.seen.sign_in = sign_in;
    known.seen.quota = Some(quota());
    known
}

#[test]
fn an_installed_one_stays_so_while_linux_is_off() {
    let mut known = Known::default();
    let unread = known.status();
    assert_eq!(unread.setup, ProviderSetup::Waiting);
    assert_eq!(unread.sign_in, ProviderSignIn::Unread);
    let percent = Some(40);
    known.take_install(&AgyInstall::Installing { percent }, "claude1");
    assert_eq!(known.status().setup, ProviderSetup::Installing { percent });
    known.take_install(&ready(), "claude1");
    let installed = known.status();
    assert_eq!(installed.setup, ProviderSetup::Ready);
    assert_eq!(installed.version.as_deref(), Some(VERSION));
    known.take_install(&AgyInstall::Waiting, "claude1");
    assert_eq!(known.status(), installed);
}

#[test]
fn a_failed_installation_names_the_account_and_why() {
    let mut known = Known::default();
    let detail = "no network".into();
    known.take_install(&AgyInstall::Failed { detail }, "claude3");
    assert!(known.has_failed_to_install());
    let ProviderSetup::Failed { error } = known.status().setup else {
        panic!("expected a failure");
    };
    assert_eq!(error.code, ErrorCode::ProviderNotInstalled);
    assert_eq!(error.param("account"), Some("claude3"));
    assert_eq!(error.param("provider"), Some("Antigravity"));
    assert_eq!(error.param("detail"), Some("no network"));
    // The next start tries again.
    known.take_install(&AgyInstall::Waiting, "claude3");
    assert_eq!(known.status().setup, ProviderSetup::Waiting);
}

#[test]
fn the_usual_limit_shows_beside_the_one_somebody_chose() {
    let mut known = Known::default();
    let usual = ProviderChatLimit { limit: 2, usual: 2 };
    assert_eq!(known.status().chat_limit, Some(usual));
    known.chat_limit = Some(5);
    let chosen = ProviderChatLimit { limit: 5, usual: 2 };
    assert_eq!(known.status().chat_limit, Some(chosen));
}

#[test]
fn whoever_signs_in_begins_afresh_and_is_counted() {
    for problem in [suspended(), key_refused()] {
        let mut known = known(key(None));
        known.seen.problem = Some(problem);
        known.signed_in(key(Some("api.example.com")));
        assert_eq!(known.seen.sign_in, key(Some("api.example.com")));
        assert_eq!(known.seen.problem, None);
        assert_eq!(known.seen.quota, None, "that was of whoever was there");
        assert_eq!(known.sign_ins, 1);
        // The same address again may have another key.
        known.signed_in(key(Some("api.example.com")));
        assert_eq!(known.sign_ins, 2);
        known.signed_out();
        assert_eq!(known.seen.sign_in, ProviderSignIn::SignedOut);
        assert_eq!(known.sign_ins, 3);
    }
}

#[test]
fn a_look_that_finds_the_same_changes_nothing() {
    for sign_in in [zoe(), key(None), ProviderSignIn::SignedOut] {
        let mut now = known(sign_in.clone());
        now.seen.problem = Some(suspended());
        let before = now.clone();
        now.take_sign_in(sign_in);
        assert_eq!(now, before);
    }
}

#[test]
fn a_look_takes_in_what_somebody_did_in_a_terminal() {
    // Before it, after it, whether it is somebody else, and how often that counts.
    for (before, now, is_other, counts) in [
        (ProviderSignIn::Unread, zoe(), false, 0),
        (ProviderSignIn::SignedOut, zoe(), true, 1),
        (ProviderSignIn::LeftBehind, zoe(), true, 1),
        (ended(), zoe(), false, 1),
        (zoe(), ended(), false, 0),
        (zoe(), account(Some("ann@example.com")), true, 1),
        (zoe(), ProviderSignIn::SignedOut, true, 0),
        // Its name alone was not known before.
        (account(None), zoe(), false, 0),
    ] {
        let mut known = known(before.clone());
        known.seen.problem = Some(suspended());
        known.take_sign_in(now.clone());
        assert_eq!(known.seen.sign_in, now);
        let is_forgotten = known.seen.problem.is_none() && known.seen.quota.is_none();
        assert_eq!(is_forgotten, is_other, "{before:?} {now:?}");
        assert_eq!(known.sign_ins, counts, "{before:?} {now:?}");
    }
}

#[test]
fn a_look_that_cannot_name_them_leaves_their_name() {
    let nameless = ProviderSignIn::Ended { email: None };
    for (before, now, shown) in [
        (zoe(), account(None), zoe()),
        (zoe(), nameless.clone(), ended()),
        (ended(), nameless, ended()),
        (ended(), account(None), zoe()),
        // Their plan is only told as they sign in.
        (starter(), zoe(), starter()),
        (starter(), account(None), starter()),
        (
            starter(),
            account(Some("ann@example.com")),
            account(Some("ann@example.com")),
        ),
    ] {
        let mut known = known(before);
        known.take_sign_in(now);
        assert_eq!(known.seen.sign_in, shown);
    }
}

#[test]
fn why_nobody_is_there_stays_told_until_somebody_is() {
    for before in [ProviderSignIn::LeftBehind, ended()] {
        let mut known = known(before.clone());
        known.take_sign_in(ProviderSignIn::SignedOut);
        assert_eq!(known.seen.sign_in, before, "Linux cannot tell why");
        known.signed_out();
        assert_eq!(known.seen.sign_in, ProviderSignIn::SignedOut);
    }
}

#[test]
fn only_its_own_end_ends_a_sign_in_under_way() {
    let mut known = known(ProviderSignIn::SignedOut);
    let started_at = Timestamp::UNIX_EPOCH;
    known.signing_in = Some(signing_in(ProviderSignInStep::Waiting));
    known.signed_in(key(None));
    known.signed_out();
    known.ended(started_at + jiff::SignedDuration::from_millis(1));
    assert!(known.signing_in.is_some(), "that was another one");
    known.ended(started_at);
    assert_eq!(known.signing_in, None);
}

#[test]
fn a_failure_shows_until_somebody_signs_in_some_other_way() {
    let waiting = signing_in(ProviderSignInStep::Waiting);
    for (under_way, now, is_kept) in [
        (failed(), zoe(), false),
        (failed(), key(None), false),
        // That one goes on, and says itself how it ends.
        (waiting, zoe(), true),
    ] {
        let mut known = known(ProviderSignIn::SignedOut);
        known.signing_in = Some(under_way.clone());
        known.take_sign_in(now);
        assert_eq!(known.signing_in.is_some(), is_kept, "{under_way:?}");
    }
}

#[test]
fn an_account_that_does_not_count_any_more_has_ended_and_a_key_is_refused() {
    let mut known = known(zoe());
    known.sign_in_ended();
    assert_eq!(known.seen.sign_in, ended());
    assert_eq!(known.seen.problem, None);
    for host in [None, Some("api.example.com")] {
        let mut known = self::known(key(host));
        known.sign_in_ended();
        assert_eq!(known.seen.sign_in, key(host), "it is there still");
        let problem = known.seen.problem.clone();
        assert!(matches!(problem, Some(ProviderProblem::KeyRefused { .. })));
        // The look that follows finds that agy's settings do not name it any more.
        known.take_sign_in(ProviderSignIn::SignedOut);
        assert_eq!(known.seen.problem, None);
    }
    let mut known = self::known(ProviderSignIn::SignedOut);
    known.sign_in_ended();
    assert_eq!(known.seen.sign_in, ProviderSignIn::SignedOut);
    assert_eq!(known.seen.problem, None);
}

#[test]
fn nothing_but_the_person_ends_a_suspension() {
    let mut known = known(zoe());
    known.take_problem(suspended());
    assert!(known.is_suspended());
    known.worked();
    known.take_settings(&Ok(()));
    known.take_settings(&settings_broken());
    known.take_problem(key_refused());
    assert_eq!(known.status().problem, Some(suspended()));
}

#[test]
fn a_turn_that_went_through_clears_a_refused_key() {
    let mut known = known(key(None));
    known.take_problem(key_refused());
    assert_eq!(known.status().problem, Some(key_refused()));
    known.worked();
    assert_eq!(known.status().problem, None);
}

#[test]
fn another_service_cannot_suspend_a_google_account() {
    let mut elsewhere = known(key(Some("relay.example.com")));
    elsewhere.take_problem(suspended());
    assert!(!elsewhere.is_suspended());
    let Some(ProviderProblem::KeyRefused { words, .. }) = elsewhere.status().problem else {
        panic!("it is a refusal like any other");
    };
    assert!(
        words.starts_with("This service has been disabled"),
        "{words}"
    );
    let mut googles = known(key(None));
    googles.take_problem(suspended());
    assert!(googles.is_suspended());
}

#[test]
fn a_key_that_is_gone_cannot_be_refused_any_more() {
    for sign_in in [zoe(), ProviderSignIn::SignedOut] {
        let mut known = known(sign_in);
        known.take_problem(key_refused());
        assert_eq!(known.status().problem, None);
    }
}

#[test]
fn broken_settings_show_until_they_can_be_read() {
    let mut known = known(zoe());
    known.take_settings(&settings_broken());
    let expected = ProviderProblem::SettingsBroken {
        file: "~/.gemini/antigravity-cli/settings.json".into(),
        words: Some("line 3".into()),
    };
    assert_eq!(known.status().problem, Some(expected.clone()));
    let stopped = Err(ApiError::new(ErrorCode::InstanceNotRunning, "off"));
    known.take_settings(&stopped);
    assert_eq!(known.status().problem, Some(expected), "that says nothing");
    known.take_settings(&Ok(()));
    assert_eq!(known.status().problem, None);
}

#[test]
fn settings_that_are_broken_are_so_whoever_is_signed_in() {
    let mut known = known(key(None));
    known.take_settings(&settings_broken());
    let broken = known.seen.problem.clone();
    assert!(broken.is_some());
    known.take_sign_in(ProviderSignIn::SignedOut);
    assert_eq!(known.seen.problem, broken);
    known.signed_in(zoe());
    assert_eq!(known.seen.problem, broken);
    known.take_settings(&Ok(()));
    assert_eq!(known.seen.problem, None);
}

#[test]
fn what_the_provider_says_is_cut_and_its_page_is_one() {
    let long = "字".repeat(3_000);
    for (page, is_kept) in [
        ("https://support.example.com/appeal", true),
        ("http://support.example.com/appeal", false),
        ("javascript:alert(1)", false),
        ("https://me:secret@example.com/", false),
    ] {
        let mut known = known(zoe());
        known.take_problem(ProviderProblem::Suspended {
            words: long.clone(),
            appeal_page: Some(page.into()),
            at: Timestamp::UNIX_EPOCH,
        });
        let Some(ProviderProblem::Suspended {
            words, appeal_page, ..
        }) = known.status().problem
        else {
            panic!("it is suspended");
        };
        assert_eq!(words.chars().count(), 2_000);
        assert_eq!(appeal_page.is_some(), is_kept, "{page}");
    }
}

#[test]
fn a_quota_read_of_whoever_was_there_before_is_not_theirs() {
    let mut known = known(zoe());
    known.seen.quota = None;
    known.take_quota(quota(), 0);
    assert_eq!(known.seen.quota, Some(quota()));
    known.signed_in(account(Some("ann@example.com")));
    known.take_quota(quota(), 0);
    assert_eq!(known.seen.quota, None);
    known.signed_in(key(None));
    known.take_quota(quota(), 2);
    assert_eq!(known.seen.quota, None, "a key has none");
}

#[test]
fn the_default_model_stays_known_while_it_is_on_the_list() {
    let model = |id: &str| cm_chat_proto::ModelChoice {
        id: id.into(),
        ..cm_chat_proto::ModelChoice::default()
    };
    let listed = |ids: &[&str], default_model: Option<&str>| KeptModels {
        models: ids.iter().map(|id| model(id)).collect(),
        default_model: default_model.map(str::to_owned),
        read_at: Some(Timestamp::UNIX_EPOCH),
    };
    let mut known = known(zoe());
    let default = |known: &Known| known.seen.models.clone().unwrap().default_model.clone();
    known.take_models(listed(&["neon", "argon"], Some("neon")));
    known.take_models(listed(&["neon"], None));
    assert_eq!(default(&known).as_deref(), Some("neon"));
    known.take_models(listed(&["argon"], None));
    assert_eq!(default(&known), None);
    assert!(!known.are_models_old);
    known.signed_in(key(None));
    assert!(known.are_models_old, "another sign-in may offer others");
}
