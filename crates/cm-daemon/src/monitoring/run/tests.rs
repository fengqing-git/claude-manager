use cm_instance::{
    HookEvent, HookLine, LineSource, MonitorLine, RefusalLine, RefusalSignal, SessionAccount,
};
use jiff::SignedDuration;

use super::lines::is_own_run;
use super::*;
use crate::claude_models::OwnRuns;
use crate::monitoring::event::WireEvent;

const GRACE: Duration = Duration::from_secs(60);

fn status(state: InstanceState, since: Timestamp) -> InstanceStatus {
    InstanceStatus {
        state,
        ..InstanceStatus::stopped(since)
    }
}

fn started(session: &str, at: Timestamp) -> HookLine {
    HookLine {
        source: LineSource::Hook,
        event: HookEvent::SessionStart,
        session: session.into(),
        project: Some("my-app".into()),
        kind: None,
        at_ms: at.as_millisecond(),
        account: SessionAccount::Own,
    }
}

/// Queues `reports` for `account` as the loop does.
fn queue(saved: &mut Saved, account: InstanceId, reports: Vec<Report>) {
    for report in reports {
        saved.push(WireEvent::new(
            report,
            "seat@example.com",
            account,
            "device",
        ));
    }
}

fn kinds(saved: &Saved) -> Vec<EventType> {
    saved.outbox.iter().map(|event| event.kind).collect()
}

fn times(saved: &Saved) -> Vec<i64> {
    saved
        .outbox
        .iter()
        .map(|event| event.occurred_at.as_millisecond())
        .collect()
}

#[test]
fn linux_comes_up_before_its_sessions_and_goes_after_they_end() {
    use EventType::*;
    for (is_after_crash, gone) in [(false, VmStopped), (true, VmFailed)] {
        let account = InstanceId::generate();
        let mut saved = Saved::default();
        let mut tracker = Tracker::new(GRACE);
        let now = Timestamp::now();
        let running = status(InstanceState::Running, now);
        let (up, reports) = linux_reports(Linux::Down, &running, is_after_crash, &mut tracker);
        assert_eq!(up, Linux::Up);
        queue(&mut saved, account, reports);
        // Linux's clock is behind: its lines still come after Linux came up.
        let behind = now - SignedDuration::from_secs(3);
        for session in ["s-1", "s-2"] {
            let reports = tracker.line(&started(session, behind), behind, Instant::now());
            queue(&mut saved, account, reports);
        }
        let stopped = status(InstanceState::Stopped, Timestamp::now());
        let (down, reports) = linux_reports(Linux::Up, &stopped, is_after_crash, &mut tracker);
        assert_eq!(down, Linux::Down);
        queue(&mut saved, account, reports);
        assert_eq!(
            kinds(&saved),
            [
                VmStarted,
                SessionStarted,
                SessionStarted,
                SessionEnded,
                SessionEnded,
                gone
            ]
        );
        let times = times(&saved);
        assert!(
            times.windows(2).all(|pair| pair[0] < pair[1]),
            "strictly later each time: {times:?}"
        );
    }
}

#[test]
fn linux_failing_ends_its_sessions_as_of_the_failure_then_reports_it() {
    use EventType::*;
    let account = InstanceId::generate();
    let mut saved = Saved::default();
    let mut tracker = Tracker::new(GRACE);
    let failed_at = Timestamp::now() - SignedDuration::from_secs(1);
    let began = failed_at - SignedDuration::from_secs(10);
    queue(
        &mut saved,
        account,
        tracker.line(&started("s-1", began), began, Instant::now()),
    );
    let failed = status(
        InstanceState::Failed {
            error: ApiError::internal("Linux stopped unexpectedly"),
        },
        failed_at,
    );
    let (state, reports) = linux_reports(Linux::Up, &failed, false, &mut tracker);
    assert_eq!(state, Linux::Failed { since: failed_at });
    queue(&mut saved, account, reports);
    assert_eq!(kinds(&saved), [SessionStarted, SessionEnded, VmFailed]);
    let at = failed_at.as_millisecond();
    assert_eq!(times(&saved), [began.as_millisecond(), at, at + 1]);

    let (_, again) = linux_reports(state, &failed, false, &mut tracker);
    assert!(again.is_empty(), "reported once");
}

#[test]
fn refusals_in_one_millisecond_are_each_queued_in_order_and_saved_with_their_category() {
    use EventType::*;
    let account = InstanceId::generate();
    let mut saved = Saved::default();
    let mut tracker = Tracker::new(GRACE);
    let at = Timestamp::now() - SignedDuration::from_secs(1);
    let line = |signal| RefusalLine {
        session: "s-1".into(),
        project: Some("my-app".into()),
        signal,
        at_ms: at.as_millisecond(),
        account: SessionAccount::Own,
    };
    queue(
        &mut saved,
        account,
        tracker.line(&started("s-1", at), at, Instant::now()),
    );
    for signal in [
        RefusalSignal::Suspected,
        RefusalSignal::Refused {
            category: Some("cyber".into()),
        },
        RefusalSignal::Refused { category: None },
    ] {
        let reports = tracker.refusal(&line(signal), at, Instant::now());
        queue(&mut saved, account, reports);
    }
    assert_eq!(
        kinds(&saved),
        [
            SessionStarted,
            SessionRefusalSuspected,
            SessionRefused,
            SessionRefused
        ]
    );
    let first = at.as_millisecond();
    assert_eq!(times(&saved), [first, first + 1, first + 2, first + 3]);
    let text = serde_json::to_vec(&saved).unwrap();
    let restarted: Saved = serde_json::from_slice(&text).unwrap();
    let categories: Vec<Option<Option<String>>> = restarted
        .outbox
        .iter()
        .map(|event| event.category.clone())
        .collect();
    assert_eq!(
        categories,
        [None, None, Some(Some("cyber".into())), Some(None)]
    );
}

/// An organization's managed hooks tell of a session when the daemon asks what Claude Code offers.
#[test]
fn a_reading_of_the_daemons_own_is_nobodys_session() {
    let runs = OwnRuns::default();
    let run = runs.begin();
    let said = |event, session: &str| {
        MonitorLine::Hook(HookLine {
            event,
            ..started(session, Timestamp::now())
        })
    };
    for event in [HookEvent::SessionStart, HookEvent::SessionEnd] {
        assert!(is_own_run(&runs, &said(event, run.session())));
        assert!(!is_own_run(&runs, &said(event, "someone-elses")));
    }
    let worked = said(HookEvent::UserPromptSubmit, run.session());
    assert!(!is_own_run(&runs, &worked), "work is never passed over");
}
