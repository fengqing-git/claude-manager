use cm_proto::{ApiError, ProviderProblem};
use pretty_assertions::assert_eq;

use super::*;
use crate::crew::fake_agy::{
    Agys, GEMINI as GEMINI_ID, OTHER as OTHER_ID, group, quota, signed_in, status, with_key,
};

fn after(minutes: i64) -> Timestamp {
    Timestamp::now() + SignedDuration::from_mins(minutes)
}

fn named(stood: &Stood) -> Vec<(Option<&str>, Option<u8>)> {
    let windows = stood.windows.iter();
    windows
        .map(|window| (window.name.as_deref(), window.used_percent))
        .collect()
}

fn now_stood(quota: &ProviderQuota, family: Option<&str>) -> Stood {
    stood(quota, family, None, Timestamp::now())
}

#[test]
fn a_model_shares_its_limits_with_those_a_conversation_counts_it_with() {
    assert_eq!(family_of_model("gemini-3.1-pro"), GEMINI);
    for model in ["claude-sonnet-4-6", "gpt-oss-120b", "anything"] {
        assert_eq!(family_of_model(model), OTHERS, "{model}");
    }
    assert_eq!(family_of_group(GEMINI_ID), Some(GEMINI));
    assert_eq!(family_of_group(OTHER_ID), Some(OTHERS));
    assert_eq!(family_of_group("gemini_argon"), None);
}

#[test]
fn a_group_at_its_limit_rests_its_own_models_alone() {
    let (soon, late) = (after(30), after(300));
    let read = quota(vec![
        group(GEMINI_ID, 100, Some(soon)),
        group(OTHER_ID, 40, Some(late)),
    ]);
    let gemini = now_stood(&read, Some(GEMINI));
    assert_eq!(gemini.limited, Some(Some(soon)));
    assert_eq!(named(&gemini), [(Some(GEMINI), Some(100))]);
    let others = now_stood(&read, Some(OTHERS));
    assert_eq!(others.limited, None);
    assert_eq!(named(&others), [(Some(OTHERS), Some(40))]);
    // Which it runs in is not known: one group that goes on may be its.
    let any = now_stood(&read, None);
    assert_eq!((any.limited, any.windows.len()), (None, 2));

    let both = quota(vec![
        group(GEMINI_ID, 100, Some(soon)),
        group(OTHER_ID, 100, Some(late)),
    ]);
    assert_eq!(now_stood(&both, None).limited, Some(Some(soon)));
    let untold = quota(vec![
        group(GEMINI_ID, 100, None),
        group(OTHER_ID, 100, Some(late)),
    ]);
    assert_eq!(now_stood(&untold, None).limited, Some(Some(late)));
    assert_eq!(now_stood(&untold, Some(GEMINI)).limited, Some(None));
}

#[test]
fn one_set_of_limits_is_of_every_model_and_a_group_nobody_knows_of_none() {
    let soon = after(30);
    for id in ["", "unnamed"] {
        let all = quota(vec![group(id, 100, Some(soon))]);
        for family in [None, Some(GEMINI), Some(OTHERS)] {
            assert_eq!(now_stood(&all, family).limited, Some(Some(soon)), "{id:?}");
        }
        assert_eq!(named(&now_stood(&all, None)), [(None, Some(100))]);
    }
    let strange = ProviderQuotaGroup {
        name: Some("Argon".into()),
        ..group("gemini_argon", 100, Some(soon))
    };
    let read = quota(vec![strange, group(GEMINI_ID, 5, Some(soon))]);
    assert_eq!(now_stood(&read, Some(GEMINI)).limited, None);
    assert_eq!(
        named(&now_stood(&read, None)),
        [(Some("Argon"), Some(100)), (Some(GEMINI), Some(5))]
    );
}

#[test]
fn a_reading_counts_until_its_window_starts_afresh() {
    let now = Timestamp::now();
    let past = quota(vec![group(GEMINI_ID, 100, Some(after(-1)))]);
    let read = now_stood(&past, Some(GEMINI));
    assert_eq!((read.limited, read.windows.len()), (None, 0));
    let undated = ProviderQuota {
        read_at: Some(now - UNDATED - SignedDuration::from_secs(1)),
        ..quota(vec![group(GEMINI_ID, 100, None)])
    };
    assert_eq!(now_stood(&undated, Some(GEMINI)).limited, None);
    let unread = ProviderQuota {
        read_at: None,
        ..quota(vec![group(GEMINI_ID, 100, Some(after(9)))])
    };
    assert_eq!(now_stood(&unread, Some(GEMINI)).limited, None);
    let soon = after(9);
    let known = quota(vec![group(GEMINI_ID, 100, Some(soon))]);
    assert_eq!(limited_until(&known, Some(GEMINI), now), Some(soon));
    // Used up, though no window of it says so.
    let elsewhere = ProviderQuotaGroup {
        is_reached: true,
        ..group(GEMINI_ID, 10, Some(soon))
    };
    let read = quota(vec![elsewhere]);
    assert_eq!(now_stood(&read, Some(GEMINI)).limited, Some(None));
}

#[test]
fn what_a_person_lifts_is_read_as_not_yet_read() {
    let account = InstanceId::generate();
    let agys = Agys::new();
    let crew = Antigravity::new(Arc::clone(&agys) as Arc<dyn ProviderAccounts>);
    agys.reads(account, quota(vec![group(GEMINI_ID, 100, Some(after(9)))]));
    let limited = |crew: &Antigravity| {
        let stood = crew.stood(account, Some(GEMINI), Timestamp::now());
        (stood.limited.is_some(), stood.windows[0].used_percent)
    };
    assert_eq!(limited(&crew), (true, Some(100)));
    crew.lift(account);
    assert_eq!(limited(&crew), (false, None));
    agys.reads(account, quota(vec![group(GEMINI_ID, 100, Some(after(9)))]));
    assert_eq!(limited(&crew), (true, Some(100)), "read since");
}

#[test]
fn an_account_says_itself_what_keeps_it_from_working() {
    let account = InstanceId::generate();
    let agys = Agys::new();
    let crew = Antigravity::new(Arc::clone(&agys) as Arc<dyn ProviderAccounts>);
    let problem = || crew.problem(account).map(|unfit| unfit.problem);
    assert_eq!(problem(), Some(CrewProblem::ProgramMissing));
    agys.sign(account, with_key());
    assert_eq!((problem(), crew.has_key(account)), (None, true));
    agys.sign(account, signed_in());
    assert_eq!((problem(), crew.has_key(account)), (None, false));
    let refused = ProviderProblem::KeyRefused {
        words: "No.".into(),
        at: Timestamp::now(),
    };
    agys.has(account, Some(refused));
    assert_eq!(problem(), Some(CrewProblem::SignedOut));
    for (code, expected) in [
        (ErrorCode::ProviderNotInstalled, CrewProblem::ProgramMissing),
        (ErrorCode::ProviderFailed, CrewProblem::CannotStart),
    ] {
        let failed = ProviderSetup::Failed {
            error: ApiError::new(code, "no room on the disk"),
        };
        let failed = ProviderStatus {
            setup: failed,
            ..status(signed_in())
        };
        agys.stands(account, failed);
        assert_eq!(problem(), Some(expected));
    }
}

#[test]
fn one_the_service_turned_down_stays_down_until_somebody_else_is_signed_in() {
    let account = InstanceId::generate();
    let agys = Agys::new();
    agys.sign(account, with_key());
    let crew = Antigravity::new(Arc::clone(&agys) as Arc<dyn ProviderAccounts>);
    let sign_in = SignIn::from(TeamMemberRef::Antigravity(account));
    assert!(!crew.stays_down(&sign_in));
    // Nothing the person does about it: a later look finds it.
    crew.turned_down(&sign_in, CrewProblem::ProgramMissing);
    assert!(!crew.stays_down(&sign_in));
    for problem in [CrewProblem::SignedOut, CrewProblem::CannotStart] {
        crew.turned_down(&sign_in, problem);
        assert!(crew.stays_down(&sign_in), "{problem:?}");
        agys.sign(account, with_key());
        assert!(!crew.stays_down(&sign_in), "{problem:?}");
    }
    crew.turned_down(&sign_in, CrewProblem::SignedOut);
    crew.lift(account);
    assert!(!crew.stays_down(&sign_in), "a person said so");
    let claude = SignIn::from(TeamMemberRef::Account(account));
    assert!(!crew.turned_down(&claude, CrewProblem::SignedOut));
    assert!(!crew.stays_down(&claude));
}
