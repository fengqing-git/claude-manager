use std::cmp::Reverse;
use std::collections::BinaryHeap;

use super::*;

const SCREEN: Duration = Duration::from_micros(16_667);

fn ms(value: u64) -> Duration {
    Duration::from_millis(value)
}

#[test]
fn holds_up_to_the_limit_and_frees_a_place_per_answer() {
    let now = Instant::now();
    let mut frames = InFlight::default();
    assert!(frames.has_room(2) && frames.is_empty());
    frames.sent(1, now, SCREEN);
    assert!(frames.has_room(2));
    assert!(!frames.has_room(1), "one at a time with an app from before");
    frames.sent(2, now, SCREEN);
    assert!(!frames.has_room(2));
    assert!(frames.answered(1, now, SCREEN));
    assert!(frames.has_room(2));
    assert_eq!(frames.len(), 1);
    assert!(frames.answered(2, now, SCREEN));
    assert!(frames.is_empty());
    assert!(
        InFlight::default().has_room(0),
        "a limit of 0 still lets one go"
    );
}

#[test]
fn ignores_answers_it_did_not_wait_for() {
    let now = Instant::now();
    let mut frames = InFlight::default();
    frames.sent(5, now, SCREEN);
    frames.sent(6, now, SCREEN);
    assert!(!frames.answered(4, now, SCREEN));
    assert!(!frames.answered(7, now, SCREEN));
    // An answer out of order frees only its own frame.
    assert!(frames.answered(6, now, SCREEN));
    assert!(!frames.answered(6, now, SCREEN), "answered once");
    assert_eq!(frames.len(), 1);
    frames.clear();
    assert!(!frames.answered(5, now, SCREEN));
}

#[test]
fn the_hello_offer_is_clamped_not_refused() {
    assert_eq!(limit_from_hello(0), 1);
    assert_eq!(limit_from_hello(1), 1);
    assert_eq!(limit_from_hello(2), 2);
    let later = cm_desktop_wire::MAX_FRAMES_IN_FLIGHT + 1;
    assert_eq!(
        limit_from_hello(later),
        cm_desktop_wire::MAX_FRAMES_IN_FLIGHT as usize
    );
}

/// What an app, this program and this computer do, in time order.
#[derive(Debug, PartialEq, Eq, PartialOrd, Ord)]
enum Event {
    /// The app committed what it drew.
    Commit,
    /// This computer answered a frame.
    Answer(u64),
    /// A keystroke reached the app.
    Key,
}

/// An app drawing `draw` after each frame callback (every time while `keys` is `None`, or
/// once per keystroke `keys` apart), and this computer answering each frame `round_trip`
/// after it went. Returns frames sent per second from 1 s to 3 s, and whether the app was
/// drawing ahead at the end.
fn simulate(
    limit: usize,
    round_trip: Duration,
    draw: Duration,
    keys: Option<Duration>,
) -> (u32, bool) {
    let start = Instant::now();
    let end = ms(3000);
    let mut frames = InFlight::default();
    let mut events = BinaryHeap::new();
    let at = |events: &mut BinaryHeap<_>, when: Duration, event| {
        events.push(Reverse((when, event)));
    };
    let (mut serial, mut counted) = (0, 0);
    let (mut is_pending, mut is_held, mut is_drawing, mut key_waiting) =
        (false, false, false, false);
    // The app starts with its callback.
    frames.released(start);
    if keys.is_none() {
        is_drawing = true;
        at(&mut events, draw, Event::Commit);
    } else {
        at(&mut events, ms(5), Event::Key);
    }
    while let Some(Reverse((now, event))) = events.pop() {
        if now > end {
            break;
        }
        let instant = start + now;
        let mut release = false;
        match event {
            Event::Commit => {
                is_drawing = false;
                frames.damaged(instant);
                is_pending = true;
                is_held = true;
            }
            Event::Answer(answered) => {
                frames.answered(answered, instant, SCREEN);
                release = is_held;
            }
            Event::Key => {
                if let Some(every) = keys {
                    at(&mut events, now + every, Event::Key);
                }
                if is_held || is_drawing {
                    key_waiting = true;
                } else {
                    is_drawing = true;
                    at(&mut events, now + draw, Event::Commit);
                }
            }
        }
        if is_pending && frames.has_room(limit) {
            serial += 1;
            frames.sent(serial, instant, SCREEN);
            is_pending = false;
            if now >= ms(1000) {
                counted += 1;
            }
            at(&mut events, now + round_trip, Event::Answer(serial));
            release |= is_held && frames.may_draw_ahead(limit);
        }
        if release {
            is_held = false;
            frames.released(instant);
            if keys.is_none() || std::mem::take(&mut key_waiting) {
                is_drawing = true;
                at(&mut events, now + draw, Event::Commit);
            }
        }
    }
    (counted / 2, frames.draws_ahead)
}

#[test]
fn a_long_round_trip_draws_ahead_and_sends_about_twice_as_often() {
    // It looks again every so often, so the end may fall in a pause from drawing ahead.
    for round_trip in [32, 45, 60, 90] {
        let (one, _) = simulate(1, ms(round_trip), ms(5), None);
        let (two, _) = simulate(2, ms(round_trip), ms(5), None);
        assert!(
            two * 10 >= one * 17,
            "{round_trip} ms: {one} → {two} per second"
        );
    }
}

#[test]
fn a_round_trip_that_makes_the_app_miss_its_refresh_draws_ahead() {
    // Like 1 vCPU and a page drawing 3 ms: 8 ms there and back, 15 ms to draw.
    let (one, _) = simulate(1, ms(8), ms(15), None);
    let (two, is_ahead) = simulate(2, ms(8), ms(15), None);
    assert!(is_ahead);
    assert!(two > one + one / 4, "{one} → {two}");
}

#[test]
fn an_app_on_time_or_slow_by_itself_waits_for_each_answer() {
    for (round_trip, draw) in [(3, 5), (8, 4), (2, 30), (4, 40)] {
        let (one, _) = simulate(1, ms(round_trip), ms(draw), None);
        let (two, is_ahead) = simulate(2, ms(round_trip), ms(draw), None);
        assert!(
            !is_ahead,
            "{round_trip} ms there and back, {draw} ms to draw"
        );
        assert_eq!(one, two);
    }
}

#[test]
fn typing_on_a_short_round_trip_is_untouched_and_on_a_long_one_waits_less() {
    let (one, _) = simulate(1, ms(3), ms(5), Some(ms(70)));
    let (two, is_ahead) = simulate(2, ms(3), ms(5), Some(ms(70)));
    assert!(!is_ahead);
    assert_eq!(one, two);
    // 60 ms there and back, keys every 40 ms: a keystroke need not wait for the answer to
    // the last one.
    let (one, _) = simulate(1, ms(60), ms(5), Some(ms(40)));
    let (two, _) = simulate(2, ms(60), ms(5), Some(ms(40)));
    assert!(two > one + one / 4, "{one} → {two}");
    // Slower keys: each frame is answered before the next keystroke anyway.
    let (one, _) = simulate(1, ms(60), ms(5), Some(ms(70)));
    let (two, _) = simulate(2, ms(60), ms(5), Some(ms(70)));
    assert!(two >= one, "{one} → {two}");
}

#[test]
fn drawing_ahead_stops_when_the_app_goes_idle_or_answers_come_fast() {
    let start = Instant::now();
    let mut frames = InFlight::default();
    let mut now = start;
    let mut serial = 0;
    // Answers 50 ms after each frame, the app drawing 5 ms after each answer.
    for _ in 0..6 {
        frames.released(now);
        now += ms(5);
        frames.damaged(now);
        serial += 1;
        frames.sent(serial, now, SCREEN);
        now += ms(50);
        frames.answered(serial, now, SCREEN);
    }
    assert!(frames.draws_ahead);
    // Idle for 200 ms after its callback: the next frame starts afresh.
    frames.released(now);
    now += ms(200);
    frames.damaged(now);
    serial += 1;
    frames.sent(serial, now, SCREEN);
    assert!(!frames.draws_ahead);

    let mut frames = InFlight {
        draws_ahead: true,
        ..InFlight::default()
    };
    for serial in 1..=8 {
        frames.sent(serial, now, SCREEN);
        frames.answered(serial, now + ms(2), SCREEN);
    }
    assert!(!frames.draws_ahead, "eight fast answers");

    let mut frames = InFlight {
        draws_ahead: true,
        ..InFlight::default()
    };
    for serial in 1..=u64::from(PROBE_FRAMES) {
        frames.released(now);
        frames.damaged(now);
        frames.sent(serial, now, SCREEN);
        frames.answered(serial, now + ms(40), SCREEN);
    }
    assert!(!frames.draws_ahead, "looks again after a while");
}

#[test]
fn forgetting_the_window_forgets_drawing_ahead() {
    let mut frames = InFlight {
        draws_ahead: true,
        latency_run: 2,
        ..InFlight::default()
    };
    frames.clear();
    assert!(!frames.draws_ahead);
    assert_eq!(frames.latency_run, 0);
}
