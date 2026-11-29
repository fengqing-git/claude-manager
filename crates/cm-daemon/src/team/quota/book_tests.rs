use super::*;

fn at(seconds: i64) -> Timestamp {
    Timestamp::from_second(1_800_000_000 + seconds).unwrap()
}

fn used(percent: u8, resets_in: i64, observed: i64) -> Reading {
    Reading {
        used_percent: Some(percent),
        resets_at: Some(at(resets_in)),
        is_limited: percent >= 100,
        observed_at: at(observed),
    }
}

const HOUR: i64 = 3600;

#[test]
fn an_account_never_read_has_room() {
    let book = QuotaBook::default();
    let standing = book.standing(InstanceId::generate(), at(0));
    assert_eq!(standing.state(), TeamQuotaState::Available);
    assert!(standing.windows.is_empty());
}

#[test]
fn a_reached_five_hour_limit_waits_and_a_weekly_one_hands_over() {
    let mut book = QuotaBook::default();
    let (tim, ultra) = (InstanceId::generate(), InstanceId::generate());
    book.observe(tim, "five_hour", used(100, 2 * HOUR, 0));
    book.observe(ultra, "seven_day", used(100, 3 * 24 * HOUR, 0));
    let tim = book.standing(tim, at(1));
    assert_eq!(tim.limited, Some((TeamQuotaWindow::FiveHour, at(2 * HOUR))));
    assert!(!tim.hands_over(at(1)));
    let ultra = book.standing(ultra, at(1));
    assert_eq!(
        ultra.limited,
        Some((TeamQuotaWindow::Weekly, at(3 * 24 * HOUR)))
    );
    assert!(ultra.hands_over(at(1)));
}

#[test]
fn a_weekly_limit_about_to_reset_waits() {
    let mut book = QuotaBook::default();
    let ultra = InstanceId::generate();
    book.observe(ultra, "seven_day_opus", used(100, 40 * 60, 0));
    let standing = book.standing(ultra, at(0));
    assert_eq!(standing.state(), TeamQuotaState::Limited);
    assert!(!standing.hands_over(at(0)));
}

#[test]
fn the_weekly_limit_decides_when_both_are_reached() {
    let mut book = QuotaBook::default();
    let ultra = InstanceId::generate();
    book.observe(ultra, "five_hour", used(100, 2 * HOUR, 0));
    book.observe(ultra, "seven_day", used(100, 2 * 24 * HOUR, 0));
    let standing = book.standing(ultra, at(0));
    assert_eq!(
        standing.limited,
        Some((TeamQuotaWindow::Weekly, at(2 * 24 * HOUR)))
    );
}

#[test]
fn nearly_full_from_ninety_percent_of_five_hours_or_ninety_five_of_the_week() {
    let mut book = QuotaBook::default();
    let (a, b, c) = (
        InstanceId::generate(),
        InstanceId::generate(),
        InstanceId::generate(),
    );
    book.observe(a, "five_hour", used(89, HOUR, 0));
    book.observe(b, "five_hour", used(90, HOUR, 0));
    book.observe(c, "seven_day", used(94, 24 * HOUR, 0));
    assert_eq!(book.standing(a, at(0)).state(), TeamQuotaState::Available);
    assert_eq!(
        book.standing(b, at(0)).nearly_full,
        Some((TeamQuotaWindow::FiveHour, Some(at(HOUR))))
    );
    assert_eq!(book.standing(c, at(0)).state(), TeamQuotaState::Available);
    book.observe(c, "seven_day", used(95, 24 * HOUR, 5));
    assert_eq!(book.standing(c, at(10)).state(), TeamQuotaState::NearlyFull);
}

#[test]
fn a_window_that_reset_since_counts_as_empty() {
    let mut book = QuotaBook::default();
    let ultra = InstanceId::generate();
    book.observe(ultra, "five_hour", used(100, HOUR, 0));
    assert_eq!(
        book.standing(ultra, at(HOUR - 1)).state(),
        TeamQuotaState::Limited
    );
    let after = book.standing(ultra, at(HOUR));
    assert_eq!(after.state(), TeamQuotaState::Available);
    assert!(after.windows.is_empty());
}

#[test]
fn a_newer_reading_replaces_an_older_one_and_not_the_other_way() {
    let mut book = QuotaBook::default();
    let ultra = InstanceId::generate();
    assert!(book.observe(ultra, "five_hour", used(100, HOUR, 10)));
    // An event read late, from before the limit.
    assert!(!book.observe(ultra, "five_hour", used(60, HOUR, 5)));
    assert_eq!(
        book.standing(ultra, at(11)).state(),
        TeamQuotaState::Limited
    );
    // A later reading after the reset says there is room again.
    assert!(book.observe(ultra, "five_hour", used(3, 6 * HOUR, 20)));
    assert_eq!(
        book.standing(ultra, at(21)).state(),
        TeamQuotaState::Available
    );
}

#[test]
fn one_models_weekly_limit_is_not_cleared_by_the_all_models_window() {
    let mut book = QuotaBook::default();
    let ultra = InstanceId::generate();
    book.observe(ultra, "seven_day_opus", used(100, 3 * 24 * HOUR, 0));
    book.observe(ultra, "seven_day", used(70, 3 * 24 * HOUR, 10));
    let standing = book.standing(ultra, at(20));
    assert_eq!(
        standing.limited.map(|(window, _)| window),
        Some(TeamQuotaWindow::Weekly)
    );
    assert_eq!(standing.windows[0].used_percent, Some(100));
}

#[test]
fn an_unnamed_limit_counts_by_how_far_its_reset_is() {
    assert_eq!(unnamed_kind(at(4 * HOUR), at(0)), "five_hour");
    assert_eq!(unnamed_kind(at(6 * HOUR), at(0)), "seven_day");
    assert_eq!(
        window_of("seven_day_overage_included"),
        Some(TeamQuotaWindow::Weekly)
    );
    assert_eq!(window_of("overage"), None);
    assert_eq!(window_of("spend_limit"), None);
}

#[test]
fn a_limit_without_a_reset_time_lasts_half_an_hour() {
    let mut book = QuotaBook::default();
    let ultra = InstanceId::generate();
    book.observe(
        ultra,
        "five_hour",
        Reading {
            used_percent: None,
            resets_at: None,
            is_limited: true,
            observed_at: at(0),
        },
    );
    assert_eq!(
        book.standing(ultra, at(29 * 60)).state(),
        TeamQuotaState::Limited
    );
    assert_eq!(
        book.standing(ultra, at(30 * 60)).state(),
        TeamQuotaState::Available
    );
}

#[test]
fn the_next_change_is_the_first_reset_that_matters() {
    let mut book = QuotaBook::default();
    let (a, b) = (InstanceId::generate(), InstanceId::generate());
    book.observe(a, "five_hour", used(20, HOUR, 0));
    book.observe(b, "five_hour", used(100, 3 * HOUR, 0));
    book.observe(b, "seven_day", used(96, 2 * HOUR, 0));
    assert_eq!(book.next_change(at(0)), Some(at(2 * HOUR)));
}

#[test]
fn a_reading_without_its_share_keeps_the_share_said_last_in_that_window() {
    let mut book = QuotaBook::default();
    let account = InstanceId::generate();
    book.observe(account, "five_hour", used(41, 3 * HOUR, 0));
    let unsaid = Reading {
        used_percent: None,
        ..used(0, 3 * HOUR, 60)
    };
    book.observe(account, "five_hour", unsaid);
    let standing = book.standing(account, at(120));
    assert_eq!(standing.windows[0].used_percent, Some(41));
    assert_eq!(standing.windows[0].observed_at, at(60));
    // After a reset the old share says nothing.
    let next_window = Reading {
        used_percent: None,
        ..used(0, 8 * HOUR, 4 * HOUR)
    };
    book.observe(account, "five_hour", next_window);
    let standing = book.standing(account, at(4 * HOUR + 1));
    assert_eq!(standing.windows[0].used_percent, None);
}

#[test]
fn lifting_a_limit_reads_its_windows_as_unread_until_claude_says_again() {
    let mut book = QuotaBook::default();
    let (ultra, tim) = (InstanceId::generate(), InstanceId::generate());
    book.observe(ultra, "five_hour", used(100, 2 * HOUR, 0));
    book.observe(ultra, "seven_day_opus", used(97, 3 * 24 * HOUR, 0));
    book.observe(ultra, "seven_day", used(40, 3 * 24 * HOUR, 0));
    book.observe(tim, "five_hour", used(100, 2 * HOUR, 0));
    let lifted = book.lift(ultra, at(60));
    let kinds: Vec<&str> = lifted.iter().map(|(kind, _)| kind.as_str()).collect();
    assert_eq!(kinds, ["five_hour", "seven_day_opus"], "what held it back");
    let standing = book.standing(ultra, at(61));
    assert_eq!(standing.state(), TeamQuotaState::Available);
    assert_eq!(
        standing.windows[0].used_percent, None,
        "5 hours: not read yet"
    );
    assert_eq!(standing.windows[0].resets_at, Some(at(2 * HOUR)));
    assert_eq!(
        standing.windows[1].used_percent,
        Some(40),
        "the weekly share stays"
    );
    assert_eq!(
        book.standing(tim, at(61)).state(),
        TeamQuotaState::Limited,
        "another account is left alone"
    );
    assert!(book.lift(ultra, at(62)).is_empty(), "nothing left to lift");
    // Its next run reports the limit again.
    assert!(book.observe(ultra, "five_hour", used(100, 2 * HOUR, 120)));
    assert_eq!(
        book.standing(ultra, at(121)).limited,
        Some((TeamQuotaWindow::FiveHour, at(2 * HOUR)))
    );
}

#[test]
fn a_limit_that_reset_already_is_not_lifted() {
    let mut book = QuotaBook::default();
    let ultra = InstanceId::generate();
    book.observe(ultra, "five_hour", used(100, HOUR, 0));
    assert!(book.lift(ultra, at(2 * HOUR)).is_empty());
    assert!(book.lift(InstanceId::generate(), at(0)).is_empty());
}
