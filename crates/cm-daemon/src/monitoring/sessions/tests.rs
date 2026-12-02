use super::*;

const GRACE: Duration = Duration::from_secs(60);
const WALL: i64 = 1_800_000_000_000;

fn line(event: HookEvent, kind: Option<HookKind>, at_ms: i64) -> HookLine {
    HookLine {
        source: LineSource::Hook,
        event,
        session: "s-1".into(),
        project: Some("my-app".into()),
        kind,
        at_ms,
        account: SessionAccount::Own,
    }
}

fn other(event: HookEvent, session: &str, project: &str, at_ms: i64) -> HookLine {
    HookLine {
        source: LineSource::Hook,
        event,
        session: session.into(),
        project: Some(project.into()),
        kind: None,
        at_ms,
        account: SessionAccount::Own,
    }
}

/// The same line as `cm` writes it.
fn from_cm(line: HookLine) -> HookLine {
    HookLine {
        source: LineSource::Cm,
        ..line
    }
}

fn kinds(reports: &[Report]) -> Vec<(EventType, Option<Activity>, Option<Reason>)> {
    reports
        .iter()
        .map(|report| (report.kind, report.activity, report.reason))
        .collect()
}

fn types(reports: &[Report]) -> Vec<(EventType, Option<&str>)> {
    reports
        .iter()
        .map(|report| (report.kind, report.session.as_deref()))
        .collect()
}

fn feed(tracker: &mut Tracker, lines: &[HookLine]) -> Vec<Report> {
    feed_at(tracker, lines, Instant::now())
}

fn feed_at(tracker: &mut Tracker, lines: &[HookLine], now: Instant) -> Vec<Report> {
    lines
        .iter()
        .flat_map(|line| tracker.line(line, Timestamp::now(), now))
        .collect()
}

#[test]
fn reports_a_session_only_when_its_state_changes() {
    let mut tracker = Tracker::new(GRACE);
    let reports = feed(
        &mut tracker,
        &[
            line(HookEvent::SessionStart, None, 1),
            line(HookEvent::UserPromptSubmit, None, 2),
            line(HookEvent::PreToolUse, Some(HookKind::Editing), 3),
            line(HookEvent::PostToolUse, Some(HookKind::Editing), 4),
            line(HookEvent::PreToolUse, Some(HookKind::Editing), 5),
            line(HookEvent::PreToolUse, Some(HookKind::Running), 6),
            line(HookEvent::PermissionRequest, Some(HookKind::Permission), 7),
            line(HookEvent::Notification, Some(HookKind::Permission), 8),
            line(HookEvent::PostToolUse, Some(HookKind::Running), 9),
            line(HookEvent::PreToolUse, Some(HookKind::Question), 10),
            line(HookEvent::PostToolUse, Some(HookKind::Question), 11),
            line(HookEvent::Stop, None, 12),
            line(HookEvent::Notification, Some(HookKind::Idle), 13),
            line(HookEvent::SessionEnd, None, 14),
        ],
    );
    use Activity::*;
    use EventType::*;
    assert_eq!(
        kinds(&reports),
        [
            (SessionStarted, None, None),
            (SessionWorking, Some(Thinking), None),
            (SessionWorking, Some(Editing), None),
            (SessionWorking, Some(Running), None),
            (SessionWaiting, None, Some(Reason::Permission)),
            (SessionWorking, Some(Running), None),
            (SessionWaiting, None, Some(Reason::Question)),
            (SessionWorking, Some(Thinking), None),
            (SessionIdle, None, None),
            (SessionEnded, None, None),
        ]
    );
    assert!(
        reports
            .iter()
            .all(|report| report.session.as_deref() == Some("s-1"))
    );
    assert!(
        reports
            .iter()
            .all(|report| report.project.as_deref() == Some("my-app"))
    );
}

#[test]
fn late_lines_and_lines_of_ended_sessions_change_nothing() {
    let mut tracker = Tracker::new(GRACE);
    let reports = feed(
        &mut tracker,
        &[
            line(HookEvent::UserPromptSubmit, None, 10),
            line(HookEvent::PermissionRequest, Some(HookKind::Permission), 30),
            // The tool call's own hook finished after the permission prompt's.
            line(HookEvent::PreToolUse, Some(HookKind::Running), 20),
            line(HookEvent::SessionEnd, None, 40),
            line(HookEvent::Stop, None, 50),
            line(HookEvent::SessionEnd, None, 60),
        ],
    );
    assert_eq!(
        kinds(&reports),
        [
            (EventType::SessionStarted, None, None),
            (EventType::SessionWorking, Some(Activity::Thinking), None),
            (EventType::SessionWaiting, None, Some(Reason::Permission)),
            (EventType::SessionEnded, None, None),
        ]
    );
}

#[test]
fn a_resumed_session_starts_again() {
    let mut tracker = Tracker::new(GRACE);
    feed(
        &mut tracker,
        &[
            line(HookEvent::SessionStart, None, WALL),
            line(HookEvent::SessionEnd, None, WALL + 1_000),
        ],
    );
    // `claude --resume` keeps the id: its SessionStart counts however soon it comes.
    let resumed = feed(
        &mut tracker,
        &[
            line(HookEvent::SessionStart, None, WALL + 2_000),
            line(HookEvent::UserPromptSubmit, None, WALL + 3_000),
        ],
    );
    assert_eq!(
        kinds(&resumed),
        [
            (EventType::SessionStarted, None, None),
            (EventType::SessionWorking, Some(Activity::Thinking), None),
        ]
    );
    // Without its SessionStart (lost, say), a line well after the end still counts.
    feed(
        &mut tracker,
        &[line(HookEvent::SessionEnd, None, WALL + 4_000)],
    );
    assert!(
        feed(&mut tracker, &[line(HookEvent::Stop, None, WALL + 5_000)]).is_empty(),
        "a hook that finished late"
    );
    let later = feed(&mut tracker, &[line(HookEvent::Stop, None, WALL + 60_000)]);
    assert_eq!(
        kinds(&later),
        [
            (EventType::SessionStarted, None, None),
            (EventType::SessionIdle, None, None),
        ]
    );
}

#[test]
fn a_session_resumed_in_a_new_terminal_ends_when_that_terminal_closes() {
    let mut tracker = Tracker::new(GRACE);
    let start = Instant::now();
    let first = SessionId::generate();
    tracker.terminal_opened(first, "/Users/me/my-app", start);
    feed_at(
        &mut tracker,
        &[line(HookEvent::SessionStart, None, WALL)],
        start,
    );
    tracker.terminal_closed(first, start + GRACE);
    let ended = tracker.tick(start + GRACE + CLOSE_GRACE, WALL + 70_000, false);
    assert_eq!(types(&ended), [(EventType::SessionEnded, Some("s-1"))]);

    // A chat tab resumes it at once: the late hooks of the old run are older than the
    // close, the new run's SessionStart is not needed to tell them apart.
    let now = start + GRACE * 2;
    let second = SessionId::generate();
    tracker.terminal_opened(second, "/Users/me/my-app", now);
    assert!(
        feed_at(
            &mut tracker,
            &[line(HookEvent::Stop, None, WALL + 69_000)],
            now
        )
        .is_empty()
    );
    let resumed = feed_at(
        &mut tracker,
        &[line(HookEvent::SessionStart, None, WALL + 71_000)],
        now,
    );
    assert_eq!(types(&resumed), [(EventType::SessionStarted, Some("s-1"))]);
    assert!(
        tracker
            .tick(now + GRACE * 2, WALL + 200_000, false)
            .is_empty()
    );
    tracker.terminal_closed(second, now + GRACE * 2);
    let ended = tracker.tick(now + GRACE * 2 + CLOSE_GRACE, WALL + 210_000, false);
    assert_eq!(types(&ended), [(EventType::SessionEnded, Some("s-1"))]);
}

#[test]
fn a_terminal_whose_hook_stays_silent_interrupts_reporting_once() {
    let mut tracker = Tracker::new(GRACE);
    let start = Instant::now();
    tracker.terminal_opened(SessionId::generate(), "/Users/me/my-app", start);
    tracker.terminal_opened(SessionId::generate(), "/Users/me/other", start);
    assert!(tracker.tick(start + GRACE / 2, WALL, false).is_empty());
    assert!(
        tracker.tick(start + GRACE, WALL, true).is_empty(),
        "still setting up"
    );
    let reports = tracker.tick(start + GRACE * 2, WALL, false);
    assert_eq!(
        kinds(&reports),
        [(EventType::ReportingInterrupted, None, None)]
    );
    assert!(reports[0].session.is_none());
    assert!(tracker.tick(start + GRACE * 3, WALL, false).is_empty());
    let reports = tracker.line(
        &line(HookEvent::SessionStart, None, 1),
        Timestamp::now(),
        start + GRACE * 3,
    );
    assert_eq!(
        kinds(&reports),
        [
            (EventType::ReportingResumed, None, None),
            (EventType::SessionStarted, None, None),
        ]
    );
}

#[test]
fn a_terminal_that_spoke_up_in_time_is_fine_and_ends_its_session_when_closed() {
    let mut tracker = Tracker::new(GRACE);
    let start = Instant::now();
    let terminal = SessionId::generate();
    tracker.terminal_opened(terminal, "/Users/me/my-app", start);
    tracker.line(
        &line(HookEvent::SessionStart, None, 1),
        Timestamp::now(),
        start,
    );
    assert!(tracker.tick(start + GRACE * 2, WALL, false).is_empty());
    tracker.terminal_closed(terminal, start + GRACE * 2);
    assert!(
        tracker
            .tick(start + GRACE * 2 + CLOSE_GRACE / 2, WALL, false)
            .is_empty()
    );
    let reports = tracker.tick(start + GRACE * 2 + CLOSE_GRACE, WALL, false);
    assert_eq!(kinds(&reports), [(EventType::SessionEnded, None, None)]);
    assert_eq!(reports[0].session.as_deref(), Some("s-1"));
}

#[test]
fn a_terminal_cleared_with_its_session_takes_the_next_one() {
    let mut tracker = Tracker::new(GRACE);
    let start = Instant::now();
    let terminal = SessionId::generate();
    tracker.terminal_opened(terminal, "/Users/me/my-app", start);
    let later = start + GRACE * 3;
    feed_at(
        &mut tracker,
        &[line(HookEvent::SessionStart, None, 1)],
        start,
    );
    // `/clear`: the session ends and another starts in the same terminal.
    feed_at(
        &mut tracker,
        &[
            line(HookEvent::SessionEnd, None, 2),
            other(HookEvent::SessionStart, "s-2", "my-app", 3),
        ],
        later,
    );
    assert!(tracker.tick(later + GRACE * 2, WALL, false).is_empty());
    tracker.terminal_closed(terminal, later + GRACE * 2);
    let reports = tracker.tick(later + GRACE * 2 + CLOSE_GRACE, WALL, false);
    assert_eq!(types(&reports), [(EventType::SessionEnded, Some("s-2"))]);
}

#[test]
fn a_session_from_elsewhere_is_never_ended_for_a_terminal_closing() {
    let mut tracker = Tracker::new(GRACE);
    let start = Instant::now();
    let terminal = SessionId::generate();
    tracker.terminal_opened(terminal, "/Users/me/my-app", start);
    // `claude -p` from a shell in another folder, before the terminal's own session.
    feed_at(
        &mut tracker,
        &[other(HookEvent::SessionStart, "script", "tools", 1)],
        start,
    );
    feed_at(
        &mut tracker,
        &[line(HookEvent::SessionStart, None, 2)],
        start,
    );
    // And one in the same folder once the terminal has its session.
    feed_at(
        &mut tracker,
        &[other(HookEvent::SessionStart, "shell", "my-app", 3)],
        start,
    );
    tracker.terminal_closed(terminal, start + GRACE);
    let reports = tracker.tick(start + GRACE + CLOSE_GRACE, WALL, false);
    assert_eq!(types(&reports), [(EventType::SessionEnded, Some("s-1"))]);
    let more = feed(
        &mut tracker,
        &[
            other(HookEvent::UserPromptSubmit, "script", "tools", 4),
            other(HookEvent::UserPromptSubmit, "shell", "my-app", 5),
        ],
    );
    assert_eq!(
        types(&more),
        [
            (EventType::SessionWorking, Some("script")),
            (EventType::SessionWorking, Some("shell")),
        ],
        "both go on"
    );
}

#[test]
fn a_terminal_in_a_worktree_still_gets_its_session() {
    let mut tracker = Tracker::new(GRACE);
    let start = Instant::now();
    let terminal = SessionId::generate();
    tracker.terminal_opened(terminal, "/Users/me/my-app", start);
    // `claude --worktree` runs in a folder of its own.
    feed_at(
        &mut tracker,
        &[other(HookEvent::SessionStart, "s-w", "fix-login", 1)],
        start,
    );
    assert!(
        tracker.tick(start + GRACE * 2, WALL, false).is_empty(),
        "not silent"
    );
    // Only a session that starts: other lines of a session never bind it.
    tracker.terminal_opened(SessionId::generate(), "/Users/me/my-app", start + GRACE);
    feed_at(
        &mut tracker,
        &[other(HookEvent::UserPromptSubmit, "s-x", "my-app", 2)],
        start + GRACE,
    );
    let reports = tracker.tick(start + GRACE * 3, WALL, false);
    assert_eq!(
        types(&reports),
        [(EventType::ReportingInterrupted, None)],
        "the second terminal's own session never started"
    );
    tracker.terminal_closed(terminal, start + GRACE * 3);
    let reports = tracker.tick(start + GRACE * 3 + CLOSE_GRACE, WALL, false);
    assert_eq!(types(&reports), [(EventType::SessionEnded, Some("s-w"))]);
}

#[test]
fn a_closed_terminal_whose_session_said_goodbye_reports_nothing_more() {
    let mut tracker = Tracker::new(GRACE);
    let start = Instant::now();
    let terminal = SessionId::generate();
    tracker.terminal_opened(terminal, "/Users/me/my-app", start);
    feed(&mut tracker, &[line(HookEvent::SessionStart, None, 1)]);
    tracker.terminal_closed(terminal, start);
    let ended = feed(&mut tracker, &[line(HookEvent::SessionEnd, None, 2)]);
    assert_eq!(kinds(&ended), [(EventType::SessionEnded, None, None)]);
    assert!(
        tracker
            .tick(start + CLOSE_GRACE * 2, WALL, false)
            .is_empty()
    );
}

#[test]
fn a_session_unheard_for_long_ends_unless_its_terminal_is_open() {
    let mut tracker = Tracker::new(GRACE);
    let start = Instant::now();
    tracker.terminal_opened(SessionId::generate(), "/Users/me/my-app", start);
    feed_at(
        &mut tracker,
        &[
            line(HookEvent::SessionStart, None, WALL),
            other(HookEvent::SessionStart, "killed", "tools", WALL),
        ],
        start,
    );
    assert!(
        tracker
            .tick(start + SILENT_SESSION / 2, WALL, false)
            .is_empty()
    );
    let reports = tracker.tick(start + SILENT_SESSION, WALL, false);
    assert_eq!(types(&reports), [(EventType::SessionEnded, Some("killed"))]);
    let back = feed_at(
        &mut tracker,
        &[other(
            HookEvent::UserPromptSubmit,
            "killed",
            "tools",
            WALL + 60_000,
        )],
        start + SILENT_SESSION,
    );
    assert_eq!(
        types(&back),
        [
            (EventType::SessionStarted, Some("killed")),
            (EventType::SessionWorking, Some("killed")),
        ],
        "it was only idle"
    );
}

#[test]
fn a_new_session_beyond_the_limit_ends_the_quietest() {
    let mut tracker = Tracker::new(GRACE);
    let start = Instant::now();
    for index in 0..MAX_SESSIONS {
        let at = start + Duration::from_secs(index as u64);
        let id = format!("s-{index}");
        feed_at(
            &mut tracker,
            &[other(HookEvent::SessionStart, &id, "a", 1)],
            at,
        );
    }
    let now = start + Duration::from_secs(MAX_SESSIONS as u64);
    feed_at(&mut tracker, &[other(HookEvent::Stop, "s-0", "a", 2)], now);
    let reports = feed_at(
        &mut tracker,
        &[other(HookEvent::SessionStart, "new", "a", 3)],
        now,
    );
    assert_eq!(
        types(&reports),
        [
            (EventType::SessionEnded, Some("s-1")),
            (EventType::SessionStarted, Some("new")),
        ]
    );
}

#[test]
fn linux_going_away_ends_every_session() {
    let mut tracker = Tracker::new(GRACE);
    let mut other = line(HookEvent::SessionStart, None, 1);
    other.session = "s-2".into();
    feed(
        &mut tracker,
        &[line(HookEvent::SessionStart, None, 1), other],
    );
    let reports = tracker.end_all(WALL, Instant::now());
    assert_eq!(reports.len(), 2);
    assert!(
        reports
            .iter()
            .all(|report| report.kind == EventType::SessionEnded)
    );
    assert!(tracker.end_all(WALL, Instant::now()).is_empty());
}

#[test]
fn once_the_hook_writes_about_a_session_cms_lines_about_it_are_left_out() {
    use Activity::*;
    use EventType::*;
    let mut tracker = Tracker::new(GRACE);
    let at = |event: HookEvent, kind: Option<HookKind>, at_ms: i64| line(event, kind, at_ms);
    let reports = feed(
        &mut tracker,
        &[
            at(HookEvent::SessionStart, None, 1),
            from_cm(at(HookEvent::SessionStart, None, 1)),
            at(HookEvent::UserPromptSubmit, None, 2),
            from_cm(at(HookEvent::UserPromptSubmit, None, 2)),
            // `cm` missed the tool another plugin kept from it; the hook didn't.
            at(HookEvent::PreToolUse, Some(HookKind::Editing), 3),
            // `cm`'s line, later and different, would move the session.
            from_cm(at(HookEvent::Stop, None, 4)),
            at(HookEvent::PreToolUse, Some(HookKind::Running), 5),
            at(HookEvent::Stop, None, 6),
        ],
    );
    assert_eq!(
        kinds(&reports),
        [
            (SessionStarted, None, None),
            (SessionWorking, Some(Thinking), None),
            (SessionWorking, Some(Editing), None),
            (SessionWorking, Some(Running), None),
            (SessionIdle, None, None),
        ],
        "each change once, as the hook wrote it"
    );
    // Not even its end: the hook says when the session ends.
    let reports = feed(
        &mut tracker,
        &[
            from_cm(at(HookEvent::SessionEnd, None, 7)),
            from_cm(at(HookEvent::UserPromptSubmit, None, 60_000)),
        ],
    );
    assert!(reports.is_empty(), "{:?}", types(&reports));
    let reports = feed(&mut tracker, &[at(HookEvent::SessionEnd, None, 8)]);
    assert_eq!(types(&reports), [(SessionEnded, Some("s-1"))]);
}

#[test]
fn cms_lines_count_for_a_session_the_hook_never_wrote_about() {
    use Activity::*;
    use EventType::*;
    let mut tracker = Tracker::new(GRACE);
    let cm = |event: HookEvent, kind: Option<HookKind>, at_ms: i64| {
        from_cm(HookLine {
            kind,
            ..other(event, "s-2", "my-app", at_ms)
        })
    };
    let reports = feed(
        &mut tracker,
        &[
            cm(HookEvent::SessionStart, None, 1),
            cm(HookEvent::UserPromptSubmit, None, 2),
            cm(HookEvent::PreToolUse, Some(HookKind::Reading), 3),
            cm(HookEvent::PermissionRequest, Some(HookKind::Permission), 4),
            cm(HookEvent::Stop, None, 5),
            cm(HookEvent::SessionEnd, None, 6),
        ],
    );
    assert_eq!(
        kinds(&reports),
        [
            (SessionStarted, None, None),
            (SessionWorking, Some(Thinking), None),
            (SessionWorking, Some(Reading), None),
            (SessionWaiting, None, Some(Reason::Permission)),
            (SessionIdle, None, None),
            (SessionEnded, None, None),
        ]
    );
}

#[test]
fn the_hooks_first_lines_after_some_of_cms_count_once_without_flapping() {
    use Activity::*;
    use EventType::*;
    let mut tracker = Tracker::new(GRACE);
    let at = |event: HookEvent, kind: Option<HookKind>, at_ms: i64| line(event, kind, at_ms);
    let reports = feed(
        &mut tracker,
        &[
            // `cm` is first, then the hook's copies arrive, each run in a process of its own
            // and so timed a little later, even after `cm`'s next line.
            from_cm(at(HookEvent::SessionStart, None, 1_000)),
            from_cm(at(HookEvent::UserPromptSubmit, None, 1_010)),
            from_cm(at(HookEvent::PreToolUse, Some(HookKind::Editing), 1_020)),
            at(HookEvent::SessionStart, None, 1_080),
            at(HookEvent::UserPromptSubmit, None, 1_090),
            at(HookEvent::PreToolUse, Some(HookKind::Editing), 1_100),
            // `cm`'s next line is left out from now on; the hook's own counts.
            from_cm(at(HookEvent::PreToolUse, Some(HookKind::Running), 1_200)),
            at(HookEvent::PreToolUse, Some(HookKind::Running), 1_280),
        ],
    );
    assert_eq!(
        kinds(&reports),
        [
            (SessionStarted, None, None),
            (SessionWorking, Some(Thinking), None),
            (SessionWorking, Some(Editing), None),
            (SessionWorking, Some(Running), None),
        ],
        "no change twice, none undone"
    );

    // A copy matches only a line of `cm`'s from around its time: later, the same kind of
    // line is a change of its own.
    let reports = feed(
        &mut tracker,
        &[
            at(HookEvent::Stop, None, 2_000),
            at(HookEvent::UserPromptSubmit, None, 20_000),
        ],
    );
    assert_eq!(
        kinds(&reports),
        [
            (SessionIdle, None, None),
            (SessionWorking, Some(Thinking), None)
        ]
    );
}

#[test]
fn the_hooks_copies_count_once_in_any_order() {
    use EventType::*;
    let mut tracker = Tracker::new(GRACE);
    let at = |event: HookEvent, kind: Option<HookKind>, at_ms: i64| line(event, kind, at_ms);
    let reports = feed(
        &mut tracker,
        &[
            from_cm(at(HookEvent::SessionStart, None, 1_000)),
            from_cm(at(HookEvent::UserPromptSubmit, None, 1_010)),
            from_cm(at(HookEvent::PreToolUse, Some(HookKind::Editing), 1_020)),
            at(HookEvent::PreToolUse, Some(HookKind::Editing), 1_100),
            at(HookEvent::SessionStart, None, 1_080),
            at(HookEvent::UserPromptSubmit, None, 1_090),
            at(HookEvent::Stop, None, 1_300),
        ],
    );
    assert_eq!(
        types(&reports)
            .into_iter()
            .map(|(kind, _)| kind)
            .collect::<Vec<_>>(),
        [SessionStarted, SessionWorking, SessionWorking, SessionIdle]
    );
}

#[test]
fn copies_of_cms_lines_the_hook_never_wrote_expire() {
    use EventType::*;
    let mut tracker = Tracker::new(GRACE);
    let at = |event: HookEvent, kind: Option<HookKind>, at_ms: i64| line(event, kind, at_ms);
    feed(
        &mut tracker,
        &[
            from_cm(at(HookEvent::SessionStart, None, 1_000)),
            from_cm(at(HookEvent::PreToolUse, Some(HookKind::Running), 1_010)),
        ],
    );
    let reports = feed(
        &mut tracker,
        &[
            at(HookEvent::Stop, None, 30_000),
            at(HookEvent::PreToolUse, Some(HookKind::Running), 31_000),
        ],
    );
    assert_eq!(
        types(&reports),
        [(SessionIdle, Some("s-1")), (SessionWorking, Some("s-1"))],
        "the running tool long after isn't taken for a copy"
    );
}

#[test]
fn a_usage_reading_resumes_reporting_and_keeps_its_session_heard() {
    let mut tracker = Tracker::new(GRACE);
    let start = Instant::now();
    feed_at(
        &mut tracker,
        &[line(HookEvent::SessionStart, None, 1)],
        start,
    );
    assert!(tracker.interrupted(None).is_some());
    let later = start + SILENT_SESSION - Duration::from_secs(1);
    let resumed = tracker.usage("s-1", later);
    assert_eq!(
        resumed.map(|report| report.kind),
        Some(EventType::ReportingResumed)
    );
    assert!(tracker.usage("s-1", later).is_none(), "once");
    let reports = tracker.tick(start + SILENT_SESSION, WALL, false);
    assert!(
        reports.is_empty(),
        "heard from lately: {:?}",
        types(&reports)
    );
    let reports = feed(&mut tracker, &[from_cm(line(HookEvent::Stop, None, 2))]);
    assert!(
        reports.is_empty(),
        "the hook wrote about it; a reading doesn't change that"
    );
}

#[test]
fn the_sessions_the_hook_wrote_about_are_remembered_up_to_a_limit() {
    let mut tracker = Tracker::new(GRACE);
    let hooked = |tracker: &mut Tracker, session: &str| {
        feed(tracker, &[other(HookEvent::SessionEnd, session, "p", 1)]);
    };
    hooked(&mut tracker, "first");
    hooked(&mut tracker, "kept");
    for n in 0..HOOKED - 2 {
        hooked(&mut tracker, &format!("s-{n}"));
    }
    // Heard from again, so it is the newest.
    hooked(&mut tracker, "kept");
    hooked(&mut tracker, "one-more");
    assert_eq!(tracker.hooked.len(), HOOKED);
    let counts_from_cm = |tracker: &mut Tracker, session: &str| {
        let start = from_cm(other(HookEvent::SessionStart, session, "p", 1));
        !feed(tracker, &[start]).is_empty()
    };
    assert!(
        counts_from_cm(&mut tracker, "first"),
        "the least recent went"
    );
    assert!(!counts_from_cm(&mut tracker, "kept"));
}

fn refused(session: &str, category: Option<&str>, at_ms: i64) -> RefusalLine {
    RefusalLine {
        session: session.into(),
        project: Some("my-app".into()),
        signal: RefusalSignal::Refused {
            category: category.map(str::to_owned),
        },
        at_ms,
        account: SessionAccount::Own,
    }
}

fn suspected(session: &str, at_ms: i64) -> RefusalLine {
    RefusalLine {
        signal: RefusalSignal::Suspected,
        ..refused(session, None, at_ms)
    }
}

fn categories(reports: &[Report]) -> Vec<(EventType, Option<&str>)> {
    reports
        .iter()
        .map(|report| (report.kind, report.category.as_deref()))
        .collect()
}

#[test]
fn every_refusal_is_reported_without_changing_the_sessions_state() {
    use EventType::*;
    let mut tracker = Tracker::new(GRACE);
    let mut reports = feed(
        &mut tracker,
        &[
            line(HookEvent::SessionStart, None, 1),
            line(HookEvent::UserPromptSubmit, None, 2),
        ],
    );
    let now = Instant::now();
    for refusal in [
        suspected("s-1", 3),
        refused("s-1", Some("cyber"), 4),
        refused("s-1", Some("cyber"), 4),
        refused("s-1", None, 5),
    ] {
        reports.extend(tracker.refusal(&refusal, Timestamp::now(), now));
    }
    // The refused turn ends as any turn does.
    reports.extend(feed(&mut tracker, &[line(HookEvent::Stop, None, 6)]));
    assert_eq!(
        categories(&reports),
        [
            (SessionStarted, None),
            (SessionWorking, None),
            (SessionRefusalSuspected, None),
            (SessionRefused, Some("cyber")),
            (SessionRefused, Some("cyber")),
            (SessionRefused, None),
            (SessionIdle, None),
        ],
        "each one, never collapsed, and the state goes on from where it was"
    );
    assert!(reports.iter().all(|report| {
        report.session.as_deref() == Some("s-1") && report.project.as_deref() == Some("my-app")
    }));
    // A refusal timed before the newest line still happened; it moves nothing back.
    let late = tracker.refusal(&refused("s-1", Some("bio"), 2), Timestamp::now(), now);
    assert_eq!(categories(&late), [(SessionRefused, Some("bio"))]);
    let after = feed(&mut tracker, &[line(HookEvent::Stop, None, 7)]);
    assert!(after.is_empty(), "still idle: {:?}", types(&after));
}

#[test]
fn a_refusal_counts_in_a_session_the_hook_writes_about_and_starts_one_not_heard_of() {
    use EventType::*;
    let mut tracker = Tracker::new(GRACE);
    feed(
        &mut tracker,
        &[
            line(HookEvent::SessionStart, None, 1),
            from_cm(line(HookEvent::SessionStart, None, 1)),
        ],
    );
    // `cm`'s lifecycle lines about this session are left out; what only `cm` sees is not.
    let hooked = tracker.refusal(
        &refused("s-1", Some("cyber"), 2),
        Timestamp::now(),
        Instant::now(),
    );
    assert_eq!(categories(&hooked), [(SessionRefused, Some("cyber"))]);

    let at = Timestamp::from_millisecond(WALL).unwrap();
    let unknown = tracker.refusal(&suspected("s-2", WALL), at, Instant::now());
    assert_eq!(
        types(&unknown),
        [
            (SessionStarted, Some("s-2")),
            (SessionRefusalSuspected, Some("s-2"))
        ]
    );
    assert!(unknown.iter().all(|report| report.at == Some(at)));
    let reports = feed(
        &mut tracker,
        &[other(
            HookEvent::UserPromptSubmit,
            "s-2",
            "my-app",
            WALL + 1,
        )],
    );
    assert_eq!(
        kinds(&reports),
        [(SessionWorking, Some(Activity::Thinking), None)]
    );
}

#[test]
fn a_late_refusal_of_an_ended_session_counts_for_nothing_and_a_later_one_resumes_it() {
    use EventType::*;
    let mut tracker = Tracker::new(GRACE);
    feed(
        &mut tracker,
        &[
            line(HookEvent::SessionStart, None, WALL),
            line(HookEvent::SessionEnd, None, WALL + 1_000),
        ],
    );
    let now = Instant::now();
    let late = tracker.refusal(
        &refused("s-1", Some("cyber"), WALL + 2_000),
        Timestamp::now(),
        now,
    );
    assert!(late.is_empty(), "{:?}", types(&late));
    let resumed = tracker.refusal(&suspected("s-1", WALL + 60_000), Timestamp::now(), now);
    assert_eq!(
        types(&resumed),
        [
            (SessionStarted, Some("s-1")),
            (SessionRefusalSuspected, Some("s-1"))
        ]
    );
}

#[test]
fn a_refusal_resumes_reporting_keeps_its_session_heard_and_makes_room() {
    let mut tracker = Tracker::new(GRACE);
    let start = Instant::now();
    feed_at(
        &mut tracker,
        &[line(HookEvent::SessionStart, None, 1)],
        start,
    );
    assert!(tracker.interrupted(None).is_some());
    let later = start + SILENT_SESSION - Duration::from_secs(1);
    let reports = tracker.refusal(&refused("s-1", None, 2), Timestamp::now(), later);
    assert_eq!(
        categories(&reports),
        [
            (EventType::ReportingResumed, None),
            (EventType::SessionRefused, None)
        ]
    );
    let quiet = tracker.tick(start + SILENT_SESSION, WALL, false);
    assert!(quiet.is_empty(), "heard from lately: {:?}", types(&quiet));

    for index in 1..MAX_SESSIONS {
        let id = format!("s-{}", index + 1);
        feed_at(
            &mut tracker,
            &[other(HookEvent::SessionStart, &id, "a", 1)],
            later,
        );
    }
    let reports = tracker.refusal(
        &suspected("new", 3),
        Timestamp::now(),
        later + Duration::from_secs(1),
    );
    assert_eq!(
        types(&reports)[1..],
        [
            (EventType::SessionStarted, Some("new")),
            (EventType::SessionRefusalSuspected, Some("new")),
        ]
    );
    assert_eq!(reports[0].kind, EventType::SessionEnded, "room for it");
}
