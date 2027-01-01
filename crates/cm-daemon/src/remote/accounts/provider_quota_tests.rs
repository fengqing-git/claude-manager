use cm_model::Provider;
use cm_proto::{
    ProviderQuotaGroup, ProviderQuotaWindow, ProviderSetup, ProviderSignIn, ProviderStatus,
    QuotaWindowKind,
};
use pretty_assertions::assert_eq;

use super::super::providers::summary_of_provider;
use super::*;

const GEMINI_FIVE_HOUR: &str = "antigravity_gemini_five_hour";
const GEMINI_WEEKLY: &str = "antigravity_gemini_weekly";
const OTHER_FIVE_HOUR: &str = "antigravity_other_five_hour";
const OTHER_WEEKLY: &str = "antigravity_other_weekly";

fn at(minutes: i64) -> Timestamp {
    Timestamp::from_second(1_800_000_000 + minutes * 60).unwrap()
}

fn window(kind: QuotaWindowKind, percent: u8, resets: Option<i64>) -> ProviderQuotaWindow {
    ProviderQuotaWindow {
        kind,
        percent,
        resets_at: resets.map(at),
        minutes: None,
    }
}

/// Five hours that end in an hour, and a week that ends in 3000 minutes.
fn group(id: &str, five: u8, week: u8, is_reached: bool) -> ProviderQuotaGroup {
    ProviderQuotaGroup {
        id: id.to_owned(),
        name: None,
        windows: vec![
            window(QuotaWindowKind::FiveHour, five, Some(60)),
            window(QuotaWindowKind::Weekly, week, Some(3000)),
        ],
        is_reached,
    }
}

fn read(groups: Vec<ProviderQuotaGroup>) -> ProviderQuota {
    ProviderQuota {
        provider: Provider::Antigravity,
        groups,
        plan: None,
        read_at: Some(at(0)),
    }
}

/// The state, the window that decides it and until when.
fn comes_to(quota: &AccountQuota) -> (QuotaState, Option<&str>, Option<Timestamp>) {
    (quota.state, quota.window.as_deref(), quota.until)
}

fn kinds(quota: &AccountQuota) -> Vec<&str> {
    let windows = quota.windows.iter();
    windows.map(|window| window.kind.as_str()).collect()
}

#[test]
fn each_groups_windows_have_names_of_their_own() {
    let quota = quota_of(
        &read(vec![
            group("gemini", 40, 61, false),
            group("other", 3, 0, false),
        ]),
        at(1),
    );
    let all = [
        GEMINI_FIVE_HOUR,
        GEMINI_WEEKLY,
        OTHER_FIVE_HOUR,
        OTHER_WEEKLY,
    ];
    assert_eq!(kinds(&quota), all);
    assert_eq!(comes_to(&quota), (QuotaState::Available, None, None));
    let weekly = &quota.windows[1];
    assert_eq!(
        (weekly.span, weekly.used_percent),
        (QuotaSpan::Weekly, Some(61))
    );
    assert_eq!(
        (weekly.resets_at, weekly.observed_at),
        (Some(at(3000)), at(0))
    );

    let one = quota_of(&read(vec![group("", 40, 61, false)]), at(1));
    assert_eq!(
        kinds(&one),
        ["antigravity_five_hour", "antigravity_weekly"],
        "one set for all its models"
    );
    // The provider's words for a group are no name for a window.
    let worded = quota_of(&read(vec![group("Gemini 4", 40, 61, false)]), at(1));
    assert_eq!(worded, AccountQuota::default());
}

#[test]
fn a_window_counts_until_it_starts_afresh() {
    let mut quota = read(vec![group("gemini", 40, 61, false)]);
    let undated = window(QuotaWindowKind::Other, 12, None);
    quota.groups[0].windows.push(undated);
    let other = "antigravity_gemini_other";
    assert_eq!(
        kinds(&quota_of(&quota, at(29))),
        [GEMINI_FIVE_HOUR, GEMINI_WEEKLY, other]
    );
    assert_eq!(
        kinds(&quota_of(&quota, at(30))),
        [GEMINI_FIVE_HOUR, GEMINI_WEEKLY],
        "one that names no reset counts for half an hour"
    );
    assert_eq!(kinds(&quota_of(&quota, at(60))), [GEMINI_WEEKLY]);
    assert_eq!(quota_of(&quota, at(3000)), AccountQuota::default());
    quota.read_at = None;
    assert_eq!(quota_of(&quota, at(0)), AccountQuota::default());
}

#[test]
fn a_reached_limit_decides_and_then_the_fuller_week() {
    let of = |gemini, other| quota_of(&read(vec![gemini, other]), at(0));
    let one = of(
        group("gemini", 100, 70, true),
        group("other", 100, 97, false),
    );
    assert_eq!(
        comes_to(&one),
        (QuotaState::Limited, Some(GEMINI_FIVE_HOUR), Some(at(60)))
    );
    let limited: Vec<bool> = one.windows.iter().map(|window| window.is_limited).collect();
    assert_eq!(limited, [true, false, false, false]);
    let both = of(
        group("gemini", 100, 70, true),
        group("other", 20, 100, true),
    );
    assert_eq!(
        comes_to(&both),
        (QuotaState::Limited, Some(OTHER_WEEKLY), Some(at(3000)))
    );
    // None of the windows is the one that is reached: until when nobody knows.
    let nameless = of(group("gemini", 80, 70, true), group("other", 0, 0, false));
    assert_eq!(comes_to(&nameless), (QuotaState::Limited, None, None));

    let nearly = of(
        group("gemini", 99, 96, false),
        group("other", 100, 98, false),
    );
    assert_eq!(
        comes_to(&nearly),
        (QuotaState::NearlyFull, Some(OTHER_WEEKLY), Some(at(3000)))
    );
}

#[test]
fn a_key_has_no_usage_to_show() {
    let quota = read(vec![group("gemini", 40, 61, false)]);
    let told = |sign_in| {
        let status = ProviderStatus {
            setup: ProviderSetup::Ready,
            sign_in,
            ..ProviderStatus::unread(Provider::Antigravity)
        };
        summary_of_provider(&status, Some(&quota), at(0)).quota
    };
    let account = ProviderSignIn::Account {
        email: None,
        plan: None,
    };
    assert_eq!(told(account), quota_of(&quota, at(0)));
    let key = ProviderSignIn::ApiKey { host: None };
    assert_eq!(told(key), AccountQuota::default());
}
