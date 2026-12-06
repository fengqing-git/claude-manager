use cm_proto::{TeamQuotaSource, TeamQuotaState, TeamQuotaWindow};
use jiff::Timestamp;

use super::super::window::{Snapshot, Window};
use super::*;

const HOUR: i64 = 3600;

fn at(seconds: i64) -> Timestamp {
    Timestamp::from_second(1_800_000_000 + seconds).unwrap()
}

fn snapshot(source: TeamQuotaSource, observed: i64, windows: Vec<Window>) -> Snapshot {
    Snapshot::new(source, at(observed), windows)
}

fn window(minutes: u32, name: Option<&str>, used: f64, resets_in: i64) -> Window {
    Window::new(Some(minutes), name, used, Some(at(resets_in)))
}

#[test]
fn every_current_window_is_listed_unnamed_first_with_its_length_name_and_source() {
    let mut book = AgentBook::default();
    let read = snapshot(
        TeamQuotaSource::Vendor,
        0,
        vec![
            window(1440, Some("Pro"), 40.0, 5 * HOUR),
            window(1440, Some("Flash"), 3.0, 5 * HOUR),
            window(300, None, 12.0, HOUR),
        ],
    );
    assert!(book.observe("g1", &read));
    assert!(
        !book.observe("g1", &read),
        "the same reading changes nothing"
    );
    let standing = book.standing("g1", at(1));
    let listed: Vec<(Option<&str>, Option<u32>, Option<u8>)> = standing
        .windows
        .iter()
        .map(|reading| {
            (
                reading.name.as_deref(),
                reading.minutes,
                reading.used_percent,
            )
        })
        .collect();
    assert_eq!(
        listed,
        [
            (None, Some(300), Some(12)),
            (Some("Pro"), Some(1440), Some(40)),
            (Some("Flash"), Some(1440), Some(3)),
        ]
    );
    assert!(
        standing
            .windows
            .iter()
            .all(|reading| reading.source == Some(TeamQuotaSource::Vendor))
    );
    assert_eq!(standing.state(), TeamQuotaState::Available);
}

#[test]
fn a_full_window_limits_the_agent_until_its_reset() {
    let mut book = AgentBook::default();
    book.set_scope(
        "g1",
        super::super::scope::Scope::new(
            cm_proto::HostAgentKind::Gemini,
            Some("gemini-2.5-pro".into()),
        ),
    );
    book.observe(
        "g1",
        &snapshot(
            TeamQuotaSource::Vendor,
            0,
            vec![window(1440, Some("Pro"), 100.0, 6 * HOUR)],
        ),
    );
    let daily = book.standing("g1", at(1));
    assert_eq!(
        daily.limited,
        Some((TeamQuotaWindow::FiveHour, at(6 * HOUR)))
    );
    book.observe(
        "c1",
        &snapshot(
            TeamQuotaSource::AgentCommand,
            0,
            vec![
                window(300, None, 20.0, HOUR),
                window(10_080, None, 100.0, 3 * 24 * HOUR),
            ],
        ),
    );
    let weekly = book.standing("c1", at(1));
    assert_eq!(
        weekly.limited,
        Some((TeamQuotaWindow::Weekly, at(3 * 24 * HOUR)))
    );
    assert_eq!(weekly.windows[1].used_percent, Some(100));
    assert!(weekly.windows[1].is_limited);
}

#[test]
fn close_to_a_limit_takes_no_new_work_at_the_accounts_thresholds() {
    let mut book = AgentBook::default();
    book.observe(
        "a",
        &snapshot(
            TeamQuotaSource::CodexRecords,
            0,
            vec![window(300, None, 89.4, HOUR)],
        ),
    );
    assert_eq!(book.standing("a", at(1)).state(), TeamQuotaState::Available);
    book.observe(
        "a",
        &snapshot(
            TeamQuotaSource::CodexRecords,
            10,
            vec![window(300, None, 90.0, HOUR)],
        ),
    );
    assert_eq!(
        book.standing("a", at(11)).nearly_full,
        Some((TeamQuotaWindow::FiveHour, Some(at(HOUR))))
    );
    book.observe(
        "b",
        &snapshot(
            TeamQuotaSource::Vendor,
            0,
            vec![window(43_200, None, 94.0, 9 * 24 * HOUR)],
        ),
    );
    assert_eq!(book.standing("b", at(1)).state(), TeamQuotaState::Available);
}

#[test]
fn an_older_reading_never_replaces_a_newer_one() {
    let mut book = AgentBook::default();
    let fresh = snapshot(
        TeamQuotaSource::AgentCommand,
        100,
        vec![window(300, None, 30.0, HOUR)],
    );
    let old = snapshot(
        TeamQuotaSource::CodexRecords,
        50,
        vec![window(300, None, 95.0, HOUR)],
    );
    book.observe("c", &fresh);
    assert!(!book.observe("c", &old));
    assert_eq!(
        book.standing("c", at(101)).windows[0].used_percent,
        Some(30)
    );
}

#[test]
fn a_window_its_source_no_longer_names_goes_and_another_sources_stays() {
    let mut book = AgentBook::default();
    book.observe(
        "c",
        &snapshot(
            TeamQuotaSource::AgentCommand,
            0,
            vec![
                window(300, None, 10.0, HOUR),
                window(10_080, None, 20.0, 5 * 24 * HOUR),
            ],
        ),
    );
    book.observe_claude(
        "c",
        "seven_day_opus",
        Reading {
            used_percent: Some(5),
            resets_at: Some(at(2 * 24 * HOUR)),
            is_limited: false,
            observed_at: at(0),
        },
        None,
    );
    assert!(book.observe(
        "c",
        &snapshot(
            TeamQuotaSource::AgentCommand,
            60,
            vec![window(10_080, None, 21.0, 5 * 24 * HOUR)],
        ),
    ));
    let standing = book.standing("c", at(61));
    let kinds: Vec<(Option<u32>, Option<&str>)> = standing
        .windows
        .iter()
        .map(|reading| (reading.minutes, reading.name.as_deref()))
        .collect();
    assert_eq!(kinds, [(Some(10_080), None), (Some(10_080), Some("Opus"))]);
}

#[test]
fn claude_code_windows_keep_the_share_said_last_and_name_their_model() {
    let mut book = AgentBook::default();
    let resets = Some(at(HOUR));
    book.observe_claude(
        "cc",
        "five_hour",
        Reading {
            used_percent: Some(41),
            resets_at: resets,
            is_limited: false,
            observed_at: at(0),
        },
        None,
    );
    book.observe_claude(
        "cc",
        "five_hour",
        Reading {
            used_percent: None,
            resets_at: resets,
            is_limited: false,
            observed_at: at(60),
        },
        None,
    );
    assert!(!book.observe_claude(
        "cc",
        "spend",
        Reading {
            used_percent: Some(5),
            resets_at: None,
            is_limited: false,
            observed_at: at(60),
        },
        None,
    ));
    book.observe_claude(
        "cc",
        "seven_day_sonnet_only",
        Reading {
            used_percent: Some(12),
            resets_at: Some(at(2 * 24 * HOUR)),
            is_limited: false,
            observed_at: at(60),
        },
        None,
    );
    let standing = book.standing("cc", at(120));
    assert_eq!(standing.windows[0].used_percent, Some(41));
    assert_eq!(standing.windows[0].minutes, Some(300));
    assert_eq!(standing.windows[1].name.as_deref(), Some("Sonnet"));
    assert_eq!(
        standing.windows[1].source,
        Some(TeamQuotaSource::ClaudeCode)
    );
}

#[test]
fn a_person_lifts_a_limit_until_a_source_says_again() {
    let mut book = AgentBook::default();
    book.observe(
        "c",
        &snapshot(
            TeamQuotaSource::AgentCommand,
            0,
            vec![window(300, None, 100.0, HOUR)],
        ),
    );
    assert_eq!(book.standing("c", at(1)).state(), TeamQuotaState::Limited);
    assert!(book.lift("c", at(2)));
    assert!(!book.lift("c", at(3)), "nothing left to lift");
    assert_eq!(book.standing("c", at(3)).state(), TeamQuotaState::Available);
    book.observe(
        "c",
        &snapshot(
            TeamQuotaSource::AgentCommand,
            10,
            vec![window(300, None, 100.0, HOUR)],
        ),
    );
    assert_eq!(book.standing("c", at(11)).state(), TeamQuotaState::Limited);
}

#[test]
fn a_reset_ends_the_limit() {
    let mut book = AgentBook::default();
    book.observe(
        "c",
        &snapshot(
            TeamQuotaSource::AgentCommand,
            0,
            vec![
                window(300, None, 100.0, HOUR),
                window(10_080, None, 40.0, 2 * 24 * HOUR),
            ],
        ),
    );
    let after = book.standing("c", at(HOUR));
    assert_eq!(after.state(), TeamQuotaState::Available);
    assert_eq!(after.windows.len(), 1, "the reset window is not listed");
    book.retain(|agent| agent != "c");
    assert!(book.standing("c", at(1)).windows.is_empty());
}

#[test]
fn a_named_window_rests_the_agent_only_for_the_model_it_runs() {
    use cm_proto::HostAgentKind;

    use super::super::scope::Scope;

    let mut book = AgentBook::default();
    let weekly = |name, used| Window::new(Some(10_080), Some(name), used, Some(at(3 * 24 * HOUR)));
    book.observe(
        "agy",
        &snapshot(
            TeamQuotaSource::AgentCommand,
            0,
            vec![weekly("Gemini", 40.0), weekly("Claude/GPT", 100.0)],
        ),
    );
    // No model known: only unnamed windows would limit it.
    assert_eq!(
        book.standing("agy", at(1)).state(),
        TeamQuotaState::Available
    );
    book.set_scope(
        "agy",
        Scope::new(HostAgentKind::Antigravity, Some("gemini-3-pro".into())),
    );
    let standing = book.standing("agy", at(1));
    assert_eq!(
        standing.state(),
        TeamQuotaState::Available,
        "it runs Gemini"
    );
    assert_eq!(standing.windows.len(), 2, "both are still shown");
    book.set_scope(
        "agy",
        Scope::new(HostAgentKind::Antigravity, Some("claude-sonnet-4-5".into())),
    );
    assert_eq!(book.standing("agy", at(1)).state(), TeamQuotaState::Limited);

    book.observe(
        "gemini",
        &snapshot(
            TeamQuotaSource::Vendor,
            0,
            vec![
                window(1440, Some("Pro"), 20.0, 5 * HOUR),
                window(1440, Some("Flash Lite"), 100.0, 5 * HOUR),
                window(300, None, 10.0, HOUR),
            ],
        ),
    );
    book.set_scope(
        "gemini",
        Scope::new(HostAgentKind::Gemini, Some("gemini-2.5-pro".into())),
    );
    assert_eq!(
        book.standing("gemini", at(1)).state(),
        TeamQuotaState::Available
    );
    book.observe(
        "gemini",
        &snapshot(
            TeamQuotaSource::Vendor,
            60,
            vec![window(300, None, 100.0, HOUR)],
        ),
    );
    assert_eq!(
        book.standing("gemini", at(61)).state(),
        TeamQuotaState::Limited,
        "an unnamed window limits it whatever it runs"
    );
}

#[test]
fn a_family_is_limited_by_its_own_windows_whatever_the_agent_runs() {
    use cm_proto::HostAgentKind;

    use super::super::scope::Scope;

    let mut book = AgentBook::default();
    let weekly = |name, used| Window::new(Some(10_080), Some(name), used, Some(at(3 * 24 * HOUR)));
    book.observe(
        "agy",
        &snapshot(
            TeamQuotaSource::AgentCommand,
            0,
            vec![weekly("Gemini", 40.0), weekly("Claude/GPT", 100.0)],
        ),
    );
    book.set_scope(
        "agy",
        Scope::new(HostAgentKind::Antigravity, Some("claude-sonnet-4-5".into())),
    );
    assert!(book.standing("agy", at(1)).limited.is_some());
    assert!(
        book.limiting("agy", None, at(1)).limited.is_none(),
        "as a whole only what every family counts against limits it"
    );
    let gemini = book.limiting("agy", Some("Gemini"), at(1));
    assert!(gemini.limited.is_none(), "Gemini work goes on");
    assert_eq!(gemini.windows.len(), 1, "only its own window is listed");
    assert_eq!(gemini.windows[0].name.as_deref(), Some("Gemini"));
    assert!(
        book.limiting("agy", Some("claude/gpt"), at(1))
            .limited
            .is_some()
    );
}

#[test]
fn a_far_limit_nobody_could_confirm_for_an_hour_no_longer_rests_the_agent() {
    let mut book = AgentBook::default();
    let credits = Window::new(None, None, 100.0, Some(at(20 * 24 * HOUR)));
    book.observe(
        "qoder",
        &snapshot(TeamQuotaSource::Vendor, 0, vec![credits]),
    );
    assert_eq!(
        book.standing("qoder", at(2 * HOUR)).state(),
        TeamQuotaState::Limited
    );
    // Its sign-in ended: reading it again fails.
    book.read_failed("qoder", TeamQuotaSource::Vendor, at(5 * 60));
    assert_eq!(
        book.standing("qoder", at(59 * 60)).state(),
        TeamQuotaState::Limited,
        "within the hour it still holds"
    );
    let standing = book.standing("qoder", at(HOUR));
    assert_eq!(standing.state(), TeamQuotaState::Available);
    assert!(standing.windows[0].is_stale, "shown as unconfirmed");
    assert!(standing.windows[0].is_limited);
    assert_eq!(standing.windows[0].observed_at, at(0));
    // Read again: it holds as long as it says so.
    book.read_worked("qoder", TeamQuotaSource::Vendor);
    assert_eq!(
        book.standing("qoder", at(HOUR)).state(),
        TeamQuotaState::Limited
    );

    // A 5-hour limit waits for its reset whatever the reads do.
    book.observe(
        "codex",
        &snapshot(
            TeamQuotaSource::AgentCommand,
            0,
            vec![window(300, None, 100.0, 4 * HOUR)],
        ),
    );
    book.read_failed("codex", TeamQuotaSource::AgentCommand, at(60));
    assert_eq!(
        book.standing("codex", at(2 * HOUR)).state(),
        TeamQuotaState::Limited
    );
    // Another source failing says nothing of this one's reading.
    book.observe(
        "codex2",
        &snapshot(
            TeamQuotaSource::AgentCommand,
            0,
            vec![window(10_080, None, 100.0, 5 * 24 * HOUR)],
        ),
    );
    book.read_failed("codex2", TeamQuotaSource::CodexRecords, at(60));
    assert_eq!(
        book.standing("codex2", at(2 * HOUR)).state(),
        TeamQuotaState::Limited
    );
}
