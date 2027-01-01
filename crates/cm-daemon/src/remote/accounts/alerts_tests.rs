use pretty_assertions::assert_eq;

use super::*;

fn at(minutes: i64) -> Timestamp {
    Timestamp::from_second(1_800_000_000 + minutes * 60).unwrap()
}

fn limited(kind: &str, observed: i64, until: i64) -> UsageWindow {
    UsageWindow {
        kind: kind.to_owned(),
        used_percent: Some(100),
        resets_at: Some(at(until)),
        is_limited: true,
        observed_at: at(observed),
        limited_until: at(until),
    }
}

fn room(kind: &str, observed: i64) -> UsageWindow {
    UsageWindow {
        is_limited: false,
        used_percent: Some(3),
        ..limited(kind, observed, 300)
    }
}

fn events(outcome: &Outcome) -> Vec<(&str, AlertEvent)> {
    outcome
        .alerts
        .iter()
        .map(|alert| (alert.kind.as_str(), alert.event))
        .collect()
}

#[test]
fn a_reached_limit_is_told_once_and_its_end_once() {
    let account = InstanceId::generate();
    let mut alerts = Alerts::default();
    let reached = alerts.observe(account, "Work", &[limited("five_hour", 0, 120)], at(1));
    assert_eq!(
        events(&reached),
        [("five_hour", AlertEvent::Reached { until: at(120) })]
    );
    assert_eq!(reached.alerts[0].name, "Work");
    assert_eq!(reached.records.len(), 1);
    let again = alerts.observe(account, "Work", &[limited("five_hour", 5, 120)], at(6));
    assert_eq!(
        again,
        Outcome::default(),
        "the same limit is not told twice"
    );
    // The window reset: its reading no longer counts.
    let back = alerts.observe(account, "Work", &[], at(121));
    assert_eq!(events(&back), [("five_hour", AlertEvent::Restored)]);
    assert_eq!(back.records[0].restored_at, Some(at(121)));
    assert_eq!(
        alerts.observe(account, "Work", &[], at(130)),
        Outcome::default()
    );
    // A later limit of the same window is news again.
    let next = alerts.observe(account, "Work", &[limited("five_hour", 300, 420)], at(300));
    assert_eq!(
        events(&next),
        [("five_hour", AlertEvent::Reached { until: at(420) })]
    );
}

#[test]
fn a_later_reading_with_room_ends_it_and_a_moved_reset_is_kept_quietly() {
    let account = InstanceId::generate();
    let mut alerts = Alerts::default();
    alerts.observe(account, "Work", &[limited("seven_day", 0, 5000)], at(0));
    let moved = alerts.observe(account, "Work", &[limited("seven_day", 10, 5100)], at(10));
    assert!(moved.alerts.is_empty());
    assert_eq!(moved.records[0].until, Some(at(5100)));
    let back = alerts.observe(account, "Work", &[room("seven_day", 20)], at(20));
    assert_eq!(events(&back), [("seven_day", AlertEvent::Restored)]);
}

#[test]
fn a_restart_repeats_nothing() {
    let account = InstanceId::generate();
    let mut before = Alerts::default();
    let reached = before.observe(account, "Work", &[limited("five_hour", 0, 120)], at(1));
    let mut after = Alerts::load(reached.records);
    assert_eq!(after.open(), [account]);
    assert_eq!(
        after.observe(account, "Work", &[limited("five_hour", 0, 120)], at(2)),
        Outcome::default()
    );
    let back = after.observe(account, "Work", &[], at(200));
    let mut once_more = Alerts::load(back.records);
    assert!(once_more.open().is_empty());
    assert_eq!(
        once_more.observe(account, "Work", &[], at(201)),
        Outcome::default()
    );
}

#[test]
fn an_old_limit_is_kept_without_news_and_its_end_is_still_told() {
    let account = InstanceId::generate();
    let mut alerts = Alerts::default();
    let stale = alerts.observe(account, "Work", &[limited("seven_day", 0, 9000)], at(120));
    assert!(stale.alerts.is_empty());
    assert_eq!(stale.records.len(), 1);
    let back = alerts.observe(account, "Work", &[], at(9001));
    assert_eq!(events(&back), [("seven_day", AlertEvent::Restored)]);
}

#[test]
fn each_window_and_each_account_stand_apart_and_odd_windows_say_nothing() {
    let (work, demo) = (InstanceId::generate(), InstanceId::generate());
    let mut alerts = Alerts::default();
    let both = alerts.observe(
        work,
        "Work",
        &[
            limited("five_hour", 0, 120),
            limited("seven_day_opus", 0, 5000),
            limited("spend_limit", 0, 5000),
        ],
        at(1),
    );
    assert_eq!(both.alerts.len(), 2);
    alerts.observe(demo, "Demo", &[limited("five_hour", 0, 60)], at(1));
    let one_back = alerts.observe(work, "Work", &[limited("seven_day_opus", 0, 5000)], at(2));
    assert_eq!(events(&one_back), [("five_hour", AlertEvent::Restored)]);
    assert_eq!(alerts.open(), {
        let mut open = vec![work, demo];
        open.sort();
        open
    });
    alerts.forget(demo);
    assert_eq!(alerts.open(), [work]);
}

/// A window of Codex's `minutes` long, `percent` used, that starts afresh at `until`.
fn window(minutes: u32, percent: u8, until: i64) -> CodexQuotaWindow {
    CodexQuotaWindow {
        kind: CodexWindowKind::of(Some(minutes)),
        percent,
        resets_at: Some(at(until)),
        minutes: Some(minutes),
    }
}

/// What Codex said at `read`; a full window is a reached limit.
fn codex(read: i64, windows: &[CodexQuotaWindow]) -> CodexQuota {
    CodexQuota {
        windows: windows.to_vec(),
        is_reached: windows.iter().any(|window| window.percent >= 100),
        is_workspace_limit: false,
        plan: None,
        read_at: Some(at(read)),
    }
}

const FIVE_HOURS: u32 = 300;
const WEEK: u32 = 10_080;

#[test]
fn whose_a_window_is_follows_its_name() {
    for (kind, provider, name) in [
        ("five_hour", Provider::Claude, "five_hour"),
        ("seven_day_opus", Provider::Claude, "seven_day_opus"),
        ("codex_five_hour", Provider::Codex, "five_hour"),
        ("codex_weekly", Provider::Codex, "seven_day"),
        ("codex_other", Provider::Codex, "other"),
        ("codex_workspace", Provider::Codex, "workspace"),
    ] {
        assert_eq!(whose(kind), (provider, name), "{kind}");
        assert!(is_quota_kind(kind), "{kind}");
    }
}

#[test]
fn both_providers_reach_their_limits_and_are_back_each_on_its_own() {
    let account = InstanceId::generate();
    let mut alerts = Alerts::default();
    let claude = alerts.observe(account, "Work", &[limited("five_hour", 0, 120)], at(1));
    assert_eq!(
        events(&claude),
        [("five_hour", AlertEvent::Reached { until: at(120) })]
    );
    let used_up = codex(1, &[window(FIVE_HOURS, 100, 90), window(WEEK, 41, 5000)]);
    let own = alerts.observe_codex(account, "Work", Some(&used_up), at(1));
    assert_eq!(
        events(&own),
        [("codex_five_hour", AlertEvent::Reached { until: at(90) })]
    );

    // Only one was read again: the other is as it was.
    let same = &[limited("five_hour", 5, 120)];
    assert_eq!(
        alerts.observe(account, "Work", same, at(6)),
        Outcome::default()
    );
    assert_eq!(
        alerts.observe_codex(account, "Work", Some(&used_up), at(7)),
        Outcome::default()
    );

    let room = codex(80, &[window(FIVE_HOURS, 3, 380), window(WEEK, 42, 5000)]);
    let back = alerts.observe_codex(account, "Work", Some(&room), at(80));
    assert_eq!(events(&back), [("codex_five_hour", AlertEvent::Restored)]);
    assert_eq!(
        alerts.observe(account, "Work", same, at(81)),
        Outcome::default()
    );
    assert_eq!(alerts.open(), [account], "Claude's still stands");
    let back = alerts.observe(account, "Work", &[], at(121));
    assert_eq!(events(&back), [("five_hour", AlertEvent::Restored)]);
    assert!(alerts.open().is_empty());
}

#[test]
fn a_codex_with_a_week_alone_is_told_of_that_alone() {
    let account = InstanceId::generate();
    let mut alerts = Alerts::default();
    let week = codex(0, &[window(WEEK, 100, 5000)]);
    let reached = alerts.observe_codex(account, "Work", Some(&week), at(1));
    assert_eq!(
        events(&reached),
        [("codex_weekly", AlertEvent::Reached { until: at(5000) })]
    );
    let back = alerts.observe_codex(account, "Work", Some(&week), at(5000));
    assert_eq!(events(&back), [("codex_weekly", AlertEvent::Restored)]);
}

/// An API key has none.
#[test]
fn a_codex_without_windows_says_nothing() {
    let account = InstanceId::generate();
    let mut alerts = Alerts::default();
    for quota in [None, Some(&codex(0, &[]))] {
        let outcome = alerts.observe_codex(account, "Work", quota, at(1));
        assert_eq!(outcome, Outcome::default());
    }
    assert_eq!(alerts.next_end(at(1)), None);
}

/// Linux may be off by then: nobody reads it again.
#[test]
fn a_limit_of_codexs_ends_by_the_clock() {
    let account = InstanceId::generate();
    let mut alerts = Alerts::default();
    let both = codex(0, &[window(FIVE_HOURS, 100, 90), window(WEEK, 100, 5000)]);
    alerts.observe(account, "Work", &[limited("five_hour", 0, 60)], at(1));
    alerts.observe_codex(account, "Work", Some(&both), at(1));
    assert_eq!(alerts.next_end(at(1)), Some(at(90)));
    let one = alerts.observe_codex(account, "Work", Some(&both), at(90));
    assert_eq!(events(&one), [("codex_five_hour", AlertEvent::Restored)]);
    assert_eq!(alerts.next_end(at(90)), Some(at(5000)));

    // Read anew after its end, with no word of the next one.
    let mut unsaid = codex(91, &[window(FIVE_HOURS, 100, 90)]);
    unsaid.windows[0].resets_at = None;
    let outcome = alerts.observe_codex(account, "Work", Some(&unsaid), at(91));
    assert_eq!(events(&outcome), [("codex_weekly", AlertEvent::Restored)]);
}

#[test]
fn a_limit_of_codexs_that_no_longer_says_when_it_ends_keeps_the_end_it_had() {
    let account = InstanceId::generate();
    let mut alerts = Alerts::default();
    let mut week = codex(0, &[window(WEEK, 100, 5000)]);
    alerts.observe_codex(account, "Work", Some(&week), at(1));
    week.windows[0].resets_at = None;
    assert_eq!(
        alerts.observe_codex(account, "Work", Some(&week), at(2)),
        Outcome::default()
    );
}

#[test]
fn whoever_signs_out_hears_of_no_limit_that_is_over() {
    let account = InstanceId::generate();
    let mut alerts = Alerts::default();
    let week = codex(0, &[window(WEEK, 100, 5000)]);
    alerts.observe_codex(account, "Work", Some(&week), at(1));
    let gone = alerts.observe_codex(account, "Work", None, at(2));
    assert!(gone.alerts.is_empty());
    assert_eq!(gone.records[0].restored_at, Some(at(2)));
    assert!(alerts.open().is_empty());
}

#[test]
fn what_the_workspace_allows_is_told_without_a_time_and_apart_from_the_windows() {
    let account = InstanceId::generate();
    let mut alerts = Alerts::default();
    let mut capped = codex(0, &[window(FIVE_HOURS, 100, 90), window(WEEK, 30, 5000)]);
    capped.is_workspace_limit = true;
    let reached = alerts.observe_codex(account, "Work", Some(&capped), at(1));
    assert_eq!(
        events(&reached),
        [("codex_workspace", AlertEvent::ReachedUndated)]
    );
    assert_eq!(reached.records[0].until, None);
    assert_eq!(alerts.next_end(at(1)), None);
    assert_eq!(
        alerts.observe_codex(account, "Work", Some(&capped), at(2000)),
        Outcome::default()
    );
    let room = codex(2001, &[window(FIVE_HOURS, 20, 2200)]);
    let back = alerts.observe_codex(account, "Work", Some(&room), at(2001));
    assert_eq!(events(&back), [("codex_workspace", AlertEvent::Restored)]);
}

/// Neither five hours nor a week: they go by one name, until the later of them ends.
#[test]
fn windows_of_any_other_length_are_one_limit() {
    let account = InstanceId::generate();
    let mut alerts = Alerts::default();
    let mut nameless = window(FIVE_HOURS, 100, 700);
    nameless.minutes = None;
    nameless.kind = CodexWindowKind::Other;
    let quota = codex(0, &[window(43_200, 100, 5000), nameless]);
    let reached = alerts.observe_codex(account, "Work", Some(&quota), at(1));
    assert_eq!(
        events(&reached),
        [("codex_other", AlertEvent::Reached { until: at(5000) })]
    );
}

fn antigravity(read: i64, groups: &[(&str, bool, u8, i64)]) -> ProviderQuota {
    let dated: Vec<_> = groups
        .iter()
        .map(|(id, is_reached, percent, until)| (*id, *is_reached, *percent, Some(*until)))
        .collect();
    antigravity_until(read, &dated)
}

/// Its service need not say when a window starts afresh.
fn antigravity_until(read: i64, groups: &[(&str, bool, u8, Option<i64>)]) -> ProviderQuota {
    let groups = groups.iter().map(|(id, is_reached, percent, until)| {
        let window = ProviderQuotaWindow {
            kind: QuotaWindowKind::FiveHour,
            percent: *percent,
            resets_at: until.map(at),
            minutes: None,
        };
        ProviderQuotaGroup {
            id: (*id).to_owned(),
            name: None,
            windows: vec![window],
            is_reached: *is_reached,
        }
    });
    ProviderQuota {
        provider: Provider::Antigravity,
        groups: groups.collect(),
        plan: None,
        read_at: Some(at(read)),
    }
}

#[test]
fn each_group_of_antigravitys_models_is_a_limit_apart_from_codexs() {
    let account = InstanceId::generate();
    let mut alerts = Alerts::default();
    let codexs = codex(0, &[window(FIVE_HOURS, 100, 90)]);
    alerts.observe_codex(account, "Work", Some(&codexs), at(1));
    let status = agy(an_account(), None);
    let mut look = |quota: Option<&ProviderQuota>, now| {
        let said = (Some(&status), quota);
        alerts.observe_provider(Provider::Antigravity, account, "Work", said, at(now))
    };
    let first = antigravity(1, &[("gemini", true, 100, 80), ("other", false, 100, 85)]);
    let gemini = "antigravity_gemini_five_hour";
    assert_eq!(
        events(&look(Some(&first), 1)),
        [(gemini, AlertEvent::Reached { until: at(80) })],
        "the others go on past a full window"
    );
    assert_eq!(look(Some(&first), 2), Outcome::default());
    let both = antigravity(3, &[("gemini", true, 100, 80), ("other", true, 100, 85)]);
    let other = "antigravity_other_five_hour";
    assert_eq!(
        events(&look(Some(&both), 3)),
        [(other, AlertEvent::Reached { until: at(85) })]
    );
    // By the clock, though nobody read it again.
    let back = look(Some(&both), 80);
    assert_eq!(events(&back), [(gemini, AlertEvent::Restored)]);
    // Whoever signed out hears of no limit that is over.
    let gone = look(None, 81);
    assert_eq!((gone.records.len(), gone.alerts.len()), (1, 0));
    assert_eq!(alerts.open(), [account], "Codex's still stands");
    assert_eq!(alerts.next_end(at(81)), Some(at(90)));
}

fn agy(sign_in: ProviderSignIn, problem: Option<ProviderProblem>) -> ProviderStatus {
    ProviderStatus {
        sign_in,
        problem,
        ..ProviderStatus::unread(Provider::Antigravity)
    }
}

fn an_account() -> ProviderSignIn {
    ProviderSignIn::Account {
        email: None,
        plan: None,
    }
}

/// What is known of one account's agy, looked at again and again.
struct Agy {
    account: InstanceId,
    alerts: Alerts,
    status: ProviderStatus,
}

impl Agy {
    fn new(sign_in: ProviderSignIn) -> Self {
        Self {
            account: InstanceId::generate(),
            alerts: Alerts::default(),
            status: agy(sign_in, None),
        }
    }

    fn look(&mut self, quota: &ProviderQuota, now: i64) -> Outcome {
        self.look_at(Some(quota), now)
    }

    fn look_at(&mut self, quota: Option<&ProviderQuota>, now: i64) -> Outcome {
        let said = (Some(&self.status), quota);
        let agy = Provider::Antigravity;
        self.alerts
            .observe_provider(agy, self.account, "Work", said, at(now))
    }

    fn told(&mut self, quota: &ProviderQuota, now: i64) -> Vec<(String, AlertEvent)> {
        let outcome = self.look(quota, now);
        let told = outcome.alerts.into_iter();
        told.map(|alert| (alert.kind, alert.event)).collect()
    }
}

const GEMINI: &str = "antigravity_gemini_five_hour";

/// Nobody has seen yet what a real account's quota says of that.
#[test]
fn a_group_s_limit_that_says_no_end_is_told_until_a_later_reading_has_room() {
    let mut agy = Agy::new(an_account());
    let full = |read| antigravity_until(read, &[("gemini", true, 100, None)]);
    let gemini = |event| vec![(GEMINI.to_owned(), event)];
    let reached = agy.told(&full(1), 1);
    assert_eq!(reached, gemini(AlertEvent::ReachedUndated));
    // However long nobody reads it again.
    for now in [2, 60, 3000] {
        assert_eq!(agy.look(&full(1), now), Outcome::default(), "{now}");
    }
    // Its end is known after all: the same limit.
    let dated = antigravity(3001, &[("gemini", true, 100, 3100)]);
    assert_eq!(agy.told(&dated, 3001), []);
    // Read after that end, and full all the same: it is not back.
    assert_eq!(agy.told(&full(3101), 3101), []);
    let room = antigravity_until(3200, &[("gemini", false, 40, None)]);
    assert_eq!(agy.told(&room, 3200), gemini(AlertEvent::Restored));
    // Read before the end that was told, it is over by the clock.
    assert_eq!(agy.told(&dated, 3050).len(), 1);
    assert_eq!(agy.told(&full(3060), 3060), []);
    assert_eq!(agy.told(&full(3060), 3101), gemini(AlertEvent::Restored));
}

/// What a reading leaves out says nothing of it: neither that it is back nor that it goes on.
#[test]
fn a_group_that_a_reading_leaves_out_is_not_said_to_be_back() {
    let mut agy = Agy::new(an_account());
    let both = antigravity(1, &[("gemini", true, 100, 80), ("other", false, 20, 80)]);
    assert_eq!(agy.told(&both, 1).len(), 1);
    let without = antigravity(3, &[("other", false, 20, 80)]);
    assert_eq!(agy.told(&without, 3), []);
    // Its own time is up.
    let back = (GEMINI.to_owned(), AlertEvent::Restored);
    assert_eq!(agy.told(&without, 81), [back]);
}

/// Nor of one that said no end, however often it is left out, or of the group's other window.
#[test]
fn an_undated_limit_waits_for_a_reading_of_its_own_window() {
    let mut agy = Agy::new(an_account());
    let of = |read, windows: &[(QuotaWindowKind, u8)]| {
        let mut quota = antigravity_until(read, &[("gemini", true, 0, None)]);
        let group = &mut quota.groups[0];
        group.is_reached = windows.iter().any(|(_, percent)| *percent >= 100);
        let window = |(kind, percent): &(QuotaWindowKind, u8)| ProviderQuotaWindow {
            kind: *kind,
            percent: *percent,
            resets_at: None,
            minutes: None,
        };
        group.windows = windows.iter().map(window).collect();
        quota
    };
    let weekly = QuotaWindowKind::Weekly;
    let five_hour = QuotaWindowKind::FiveHour;
    assert_eq!(agy.told(&of(1, &[(five_hour, 100)]), 1).len(), 1);
    for now in [2, 400, 9000] {
        assert_eq!(agy.look(&of(now, &[]), now), Outcome::default(), "{now}");
        let other = of(now, &[(weekly, 30)]);
        assert_eq!(agy.look(&other, now), Outcome::default(), "{now}");
    }
    let back = (GEMINI.to_owned(), AlertEvent::Restored);
    let room = of(9001, &[(weekly, 30), (five_hour, 2)]);
    assert_eq!(agy.told(&room, 9001), [back]);
}

/// Nothing works before its provider lets it, whatever starts afresh meanwhile.
#[test]
fn a_limit_is_not_said_to_be_back_while_the_provider_has_switched_the_agent_off() {
    let mut agy = Agy::new(an_account());
    let full = antigravity(1, &[("gemini", true, 100, 80), ("other", false, 20, 80)]);
    assert_eq!(agy.told(&full, 1).len(), 1);
    agy.status.problem = Some(ProviderProblem::Suspended {
        words: String::new(),
        appeal_page: None,
        at: at(2),
    });
    let more = antigravity(3, &[("gemini", true, 100, 80), ("other", true, 100, 90)]);
    for now in [3, 81, 95] {
        assert_eq!(agy.look(&more, now), Outcome::default(), "{now}");
    }
    agy.status.problem = None;
    let back = (GEMINI.to_owned(), AlertEvent::Restored);
    assert_eq!(agy.told(&more, 96), [back]);
}

/// As the daemon starts: what an earlier one told is neither over nor news.
#[test]
fn before_it_is_known_how_the_agent_stands_nothing_changes() {
    let mut agy = Agy::new(an_account());
    let full = antigravity(1, &[("gemini", true, 100, 80)]);
    let kept = agy.look(&full, 1).records;
    assert_eq!(kept.len(), 1);
    agy.alerts = Alerts::load(kept);
    agy.status.sign_in = ProviderSignIn::Unread;
    assert_eq!(agy.look_at(None, 2), Outcome::default());
    agy.status.sign_in = an_account();
    assert_eq!(agy.look(&full, 3), Outcome::default(), "it was told");
}

#[test]
fn who_works_with_a_key_hears_of_no_limit() {
    let full = antigravity(1, &[("gemini", true, 100, 80)]);
    for sign_in in [
        ProviderSignIn::ApiKey { host: None },
        ProviderSignIn::ApiKey {
            host: Some("example.com".to_owned()),
        },
        ProviderSignIn::SignedOut,
        ProviderSignIn::LeftBehind,
        ProviderSignIn::Ended { email: None },
    ] {
        let mut agy = Agy::new(sign_in.clone());
        assert_eq!(agy.look(&full, 1), Outcome::default(), "{sign_in:?}");
        // Nor of the end of one from before they took the key.
        agy.status.sign_in = an_account();
        assert_eq!(agy.told(&full, 1).len(), 1);
        agy.status.sign_in = sign_in;
        let after = agy.look(&full, 2);
        assert_eq!((after.records.len(), after.alerts.len()), (1, 0));
    }
}

#[test]
fn a_shared_window_is_read_as_it_was_named() {
    use QuotaWindowKind::{FiveHour, Other, Weekly};
    for group in ["", "gemini", "other", "gemini_5"] {
        for (window, span) in [
            (FiveHour, QuotaSpan::FiveHour),
            (Weekly, QuotaSpan::Weekly),
            (Other, QuotaSpan::Unknown),
        ] {
            let kind = shared_kind(Provider::Antigravity, group, window).expect("a name");
            assert_eq!(QuotaSpan::of_kind(&kind), span, "{kind}");
            let (owner, name) = whose(&kind);
            assert_eq!(owner, Provider::Antigravity);
            let shared = Some(group).filter(|group| !group.is_empty());
            assert_eq!(shared_window(name), (shared, span), "{kind}");
        }
    }
    assert_eq!(shared_kind(Provider::Antigravity, "Gemini 4", Weekly), None);
    for provider in [Provider::Claude, Provider::Codex] {
        assert_eq!(shared_kind(provider, "gemini", Weekly), None);
    }
}
