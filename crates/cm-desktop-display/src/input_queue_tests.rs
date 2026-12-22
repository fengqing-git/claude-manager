use super::*;

/// The queue under a clock of its own, in milliseconds.
struct Linux {
    queue: InputQueue,
    start: Instant,
    /// What came out, and when.
    out: Vec<(f64, ToGuest)>,
}

fn point(x: f64, time: f64) -> PointerPoint {
    PointerPoint { x, y: 5.0, time }
}

fn motion(points: &[PointerPoint]) -> ToGuest {
    let (newest, trail) = points.split_last().unwrap();
    ToGuest::PointerMotion {
        id: 1,
        x: newest.x,
        y: newest.y,
        time: Some(newest.time),
        trail: trail.to_vec(),
    }
}

const PRESS: ToGuest = ToGuest::PointerButton {
    id: 1,
    button: 0x110,
    pressed: true,
};

impl Linux {
    fn new() -> Self {
        Self {
            queue: InputQueue::default(),
            start: Instant::now(),
            out: Vec::new(),
        }
    }

    /// Lets out everything due up to `until`, each as it is due.
    fn run(&mut self, until: f64) {
        while let Some(due) = self.queue.next_due() {
            let at = due.saturating_duration_since(self.start).as_secs_f64() * 1000.0;
            if at > until {
                return;
            }
            while let Some(message) = self.queue.pop(due) {
                self.out.push((at, message));
            }
        }
    }

    fn receive(&mut self, at: f64, message: ToGuest) {
        self.run(at);
        self.queue
            .push(message, self.start + Duration::from_secs_f64(at / 1000.0));
        self.run(at);
    }

    /// When each point came out, and its `x`.
    fn points(&self) -> Vec<(f64, f64)> {
        self.out
            .iter()
            .filter_map(|(at, message)| match message {
                ToGuest::PointerMotion {
                    x,
                    time: None,
                    trail,
                    ..
                } if trail.is_empty() => Some((*at, *x)),
                _ => None,
            })
            .collect()
    }

    fn gaps(&self) -> Vec<f64> {
        let points = self.points();
        points
            .windows(2)
            .map(|pair| pair[1].0 - pair[0].0)
            .collect()
    }
}

fn assert_close(value: f64, expected: f64, within: f64) {
    assert!(
        (value - expected).abs() <= within,
        "{value} is not within {within} of {expected}"
    );
}

/// A mouse whose points are `gap` milliseconds apart on a page of 60 frames, whose batches come
/// `late(frame)` milliseconds after their frame. Each point's `x` is its time.
fn play(gap: f64, frames: u32, late: impl Fn(u32) -> f64) -> Linux {
    let mut linux = Linux::new();
    let mut time = 0.0;
    for frame in 1..=frames {
        let end = f64::from(frame) * 1000.0 / 60.0;
        let mut points = Vec::new();
        while time < end {
            points.push(point(time, time));
            time += gap;
        }
        linux.receive(end + late(frame), motion(&points));
    }
    linux.run(f64::INFINITY);
    let sent = (time / gap).round() as usize;
    assert_eq!(linux.points().len(), sent, "none is lost");
    linux
}

#[test]
fn points_that_come_together_go_out_as_far_apart_as_they_were() {
    let mut linux = Linux::new();
    let points = [point(1.0, 500.0), point(2.0, 502.0), point(3.0, 509.0)];
    linux.receive(20.0, motion(&points));
    linux.run(f64::INFINITY);
    let out = linux.points();
    assert_eq!(
        out.iter().map(|(_, x)| *x).collect::<Vec<_>>(),
        [1.0, 2.0, 3.0]
    );
    assert_close(out[0].0, 20.0, 0.01);
    assert_close(out[1].0, 22.0, 0.01);
    assert_close(out[2].0, 29.0, 0.01);
}

#[test]
fn a_mouse_keeps_its_pace_across_frames() {
    // 250 points a second, and 125 as most mice send.
    for pace in [4.0, 8.0] {
        // Batches come up to 3 ms early or late, as a busy page's do.
        let linux = play(pace, 60, |frame| f64::from(frame * 7 % 4));
        let gaps = linux.gaps();
        let settled = &gaps[8..];
        for gap in settled {
            assert_close(*gap, pace, 1.1);
        }
        let mean = settled.iter().sum::<f64>() / settled.len() as f64;
        assert_close(mean, pace, 0.05);
    }
}

#[test]
fn no_point_is_held_for_longer_than_its_frame_needs() {
    let linux = play(4.0, 60, |_| 0.0);
    for (at, time) in linux.points() {
        // Up to a frame until its page hands it over, and up to a frame in the queue.
        assert!(at - time < 2.0 * 1000.0 / 60.0 + EASE, "held {}", at - time);
    }
}

#[test]
fn after_a_hiccup_points_go_by_a_little_faster_until_they_caught_up() {
    // The last is one point a frame, as trackpads send them.
    for pace in [4.0, 8.0, 16.7] {
        let linux = play(pace, 60, |frame| if frame == 20 { 15.0 } else { 0.0 });
        let held = |times: std::ops::Range<f64>| {
            let points = linux.points().into_iter();
            points
                .filter(|(_, time)| times.contains(time))
                .map(|(at, time)| at - time)
                .fold(0.0, f64::max)
        };
        assert_close(held(480.0..1000.0), held(160.0..280.0), EASE + 0.1);
        let slowest = linux.gaps().into_iter().fold(f64::INFINITY, f64::min);
        assert!(slowest >= pace * CATCH_UP - 0.01, "{slowest}");
    }
}

#[test]
fn what_follows_a_motion_waits_for_it_and_nothing_else_waits() {
    let mut linux = Linux::new();
    linux.receive(0.0, PRESS);
    assert_eq!(linux.out, [(0.0, PRESS)]);
    linux.receive(10.0, motion(&[point(1.0, 0.0), point(2.0, 12.0)]));
    let key = ToGuest::Key {
        code: 29,
        pressed: false,
        time: None,
    };
    linux.receive(11.0, PRESS);
    linux.receive(12.0, key.clone());
    assert_eq!(linux.out.len(), 2, "the press waits for the second point");
    linux.run(f64::INFINITY);
    let (last_point, rest) = linux.out[2..].split_first().unwrap();
    assert_close(last_point.0, 22.0, 0.01);
    assert_eq!(
        rest.iter().map(|(_, m)| m).collect::<Vec<_>>(),
        [&PRESS, &key]
    );
    assert_close(rest[1].0, 22.0, 0.01);
}

#[test]
fn a_press_or_a_scroll_where_the_pointer_rests_goes_out_at_once() {
    let mut linux = Linux::new();
    linux.receive(0.0, motion(&[point(1.0, 0.0)]));
    linux.receive(3.0, motion(&[point(1.0, 40.0)]));
    linux.receive(3.0, PRESS);
    assert_eq!(linux.out.len(), 3);
    assert_close(linux.out[2].0, 3.0, 0.01);
}

#[test]
fn an_app_from_before_moves_the_pointer_as_it_comes() {
    let mut linux = Linux::new();
    let at = |x| ToGuest::PointerMotion {
        id: 1,
        x,
        y: 5.0,
        time: None,
        trail: Vec::new(),
    };
    for step in 0..5 {
        linux.receive(f64::from(step), at(f64::from(step)));
    }
    let times: Vec<f64> = linux.points().iter().map(|(at, _)| at.round()).collect();
    assert_eq!(times, [0.0, 1.0, 2.0, 3.0, 4.0]);
}

#[test]
fn after_a_rest_or_on_another_windows_clock_a_way_starts_at_once() {
    let mut linux = Linux::new();
    linux.receive(0.0, motion(&[point(1.0, 0.0), point(2.0, 8.0)]));
    linux.receive(500.0, motion(&[point(3.0, 400.0), point(4.0, 404.0)]));
    linux.receive(520.0, motion(&[point(5.0, 9_000_000.0)]));
    linux.receive(540.0, motion(&[point(6.0, 7.0)]));
    linux.run(f64::INFINITY);
    let times: Vec<f64> = linux.points().iter().map(|(at, _)| at.round()).collect();
    assert_eq!(times, [0.0, 8.0, 500.0, 504.0, 520.0, 540.0]);
}

#[test]
fn a_page_that_hung_never_holds_the_pointer_back_for_long() {
    let mut linux = Linux::new();
    let points: Vec<PointerPoint> = (0..60)
        .map(|step| point(step.into(), f64::from(step) * 16.0))
        .collect();
    linux.receive(1000.0, motion(&points));
    linux.receive(1001.0, PRESS);
    linux.run(f64::INFINITY);
    let hold = MAX_HOLD.as_secs_f64() * 1000.0;
    assert_close(linux.out.last().unwrap().0, 1000.0 + hold, 0.01);
    for gap in linux.gaps() {
        assert_close(gap, hold / 59.0, 0.01);
    }
}

#[test]
fn takes_any_times_there_are() {
    let mut linux = Linux::new();
    for times in [
        [f64::MIN, 0.0, f64::MAX],
        [f64::MIN, f64::MAX, 0.0],
        [f64::MAX, f64::MIN, f64::MAX],
        [5.0, 5.0, 5.0],
        [9.0, 3.0, 6.0],
    ] {
        linux.receive(0.0, motion(&times.map(|time| point(time % 97.0, time))));
    }
    linux.run(f64::INFINITY);
    assert_eq!(linux.points().len(), 15);
    assert!(linux.gaps().into_iter().all(|gap| gap >= 0.0));
}

fn key(code: u32, pressed: bool, time: f64) -> ToGuest {
    ToGuest::Key {
        code,
        pressed,
        time: Some(time),
    }
}

/// Fast typing as it happened: the key, when it went down, and for how long, in milliseconds.
/// The next one often goes down before the last is up.
const TYPED: [(u32, f64, f64); 24] = [
    (20, 0.0, 92.0),
    (35, 118.0, 87.0),
    (18, 199.0, 74.0),
    (57, 291.0, 81.0),
    (16, 402.0, 103.0),
    (22, 497.0, 78.0),
    (23, 570.0, 85.0),
    (46, 661.0, 96.0),
    (37, 742.0, 71.0),
    (57, 838.0, 88.0),
    (48, 1167.0, 94.0),
    (19, 1254.0, 82.0),
    (24, 1329.0, 90.0),
    (17, 1431.0, 99.0),
    (49, 1522.0, 76.0),
    (57, 1604.0, 84.0),
    (33, 1719.0, 91.0),
    (24, 1806.0, 73.0),
    (45, 1893.0, 97.0),
    (57, 1998.0, 79.0),
    (36, 2310.0, 86.0),
    (22, 2389.0, 93.0),
    (50, 2480.0, 77.0),
    (25, 2561.0, 89.0),
];

/// Every press and release of [`TYPED`], in the order the person did them.
fn typed() -> Vec<(f64, ToGuest)> {
    let mut events: Vec<(f64, ToGuest)> = TYPED
        .iter()
        .flat_map(|&(code, down, hold)| {
            [(down, true), (down + hold, false)].map(|(at, pressed)| (at, key(code, pressed, at)))
        })
        .collect();
    events.sort_by(|(a, _), (b, _)| a.total_cmp(b));
    events
}

/// When what the person did at `times` reaches Linux. A page takes up nothing while it is
/// `busy`; it hands its events to the shell at once, but one call at a time: what happens during
/// one, `call` milliseconds long, goes together with the next.
fn handed_over(times: &[f64], call: f64, busy: &[std::ops::Range<f64>]) -> Vec<f64> {
    let mut called = f64::NEG_INFINITY;
    let mut hand_over = |time: f64| {
        let seen = busy
            .iter()
            .find(|busy| busy.contains(&time))
            .map_or(time, |busy| busy.end);
        if seen > called {
            called = seen.max(called + call);
        }
        called
    };
    times.iter().map(|time| hand_over(*time)).collect()
}

/// Lets a page hand over [`typed`], and gives when each came out with when it was done.
fn type_through(call: f64, busy: &[std::ops::Range<f64>]) -> Vec<(f64, f64)> {
    let events = typed();
    let times: Vec<f64> = events.iter().map(|(time, _)| *time).collect();
    let mut linux = Linux::new();
    for (at, (_, event)) in handed_over(&times, call, busy).into_iter().zip(&events) {
        linux.receive(at, event.clone());
    }
    linux.run(f64::INFINITY);
    let out: Vec<&ToGuest> = linux.out.iter().map(|(_, message)| message).collect();
    let sent: Vec<&ToGuest> = events.iter().map(|(_, message)| message).collect();
    assert_eq!(out, sent, "each once and in order");
    linux.out.iter().map(|(at, _)| *at).zip(times).collect()
}

/// How far each came out from the one before, less how far they really were apart.
fn errors(typed: &[(f64, f64)]) -> Vec<f64> {
    typed
        .windows(2)
        .map(|pair| (pair[1].0 - pair[0].0) - (pair[1].1 - pair[0].1))
        .collect()
}

#[test]
fn keys_that_are_gathered_on_the_way_keep_their_real_distances() {
    // Nothing on the way: each goes out as it comes.
    for (at, time) in type_through(0.0, &[]) {
        assert_close(at, time, 0.001);
    }
    for call in [4.0, 12.0] {
        let typed = type_through(call, &[]);
        for (error, pair) in errors(&typed).into_iter().zip(typed.windows(2)) {
            // One that was gathered comes late, which nobody could know before. None comes closer
            // to the one before than it was, until a pause gives back what they were held.
            let least = if pair[1].1 - pair[0].1 > PAUSE {
                -call
            } else {
                -0.001
            };
            assert!((least..=call).contains(&error), "{error} at {pair:?}");
        }
        for (at, time) in &typed {
            assert!(
                (-0.001..=call + 0.001).contains(&(at - time)),
                "{at} for {time}"
            );
        }
    }
}

#[test]
fn a_page_that_was_busy_gives_its_keys_back_their_distances() {
    // Three times as long as four frames, in each of which a key goes down before another is up.
    let busy = [560.0..625.0, 1500.0..1565.0, 2375.0..2440.0];
    let typed = type_through(4.0, &busy);
    let is_first = |time: f64| {
        busy.iter().any(|busy| {
            let mut met = typed.iter().filter(|(_, time)| busy.contains(time));
            met.next().is_some_and(|(_, first)| *first == time)
        })
    };
    for (error, pair) in errors(&typed).into_iter().zip(typed.windows(2)) {
        let gap = pair[1].1 - pair[0].1;
        let range = if is_first(pair[1].1) {
            0.0..=65.0
        } else if gap > PAUSE {
            -65.0..=0.001
        } else {
            // What they are held is given back little by little.
            gap * (CATCH_UP - 1.0) - 0.001..=4.0
        };
        assert!(range.contains(&error), "{error} at {pair:?}");
    }
    for (at, time) in &typed {
        // Within two or three keys nobody sees that they are held.
        let is_soon = busy
            .iter()
            .any(|busy| (0.0..180.0).contains(&(time - busy.start)));
        let most = if is_soon { 65.0 } else { 20.0 };
        assert!(at - time <= most, "{at} for {time}");
    }
}

#[test]
fn a_page_that_hung_never_holds_typing_back_for_long_nor_makes_keys_one() {
    let mut linux = Linux::new();
    for (_, event) in typed() {
        linux.receive(3000.0, event);
    }
    linux.run(f64::INFINITY);
    let limit = 3000.0 + MAX_KEY_HOLD.as_secs_f64() * 1000.0;
    assert!(linux.out.iter().all(|(at, _)| *at <= limit));
    let first: Vec<f64> = linux.out.iter().map(|(at, _)| *at).take(6).collect();
    for pair in first.windows(2) {
        assert!(pair[1] - pair[0] > 1.0, "{pair:?}");
    }
}

#[test]
fn a_key_held_down_comes_up_when_it_did() {
    let mut linux = Linux::new();
    linux.receive(5.0, key(30, true, 1000.0));
    linux.receive(1205.0, key(30, false, 2200.0));
    // One that comes late is not made up for by the next.
    linux.receive(1330.0, key(31, true, 2300.0));
    linux.receive(1405.0, key(31, false, 2390.0));
    linux.run(f64::INFINITY);
    let times: Vec<f64> = linux.out.iter().map(|(at, _)| at.round()).collect();
    assert_eq!(times, [5.0, 1205.0, 1330.0, 1420.0]);
}

#[test]
fn composed_text_keeps_its_distances_among_the_keys() {
    let mut linux = Linux::new();
    let preedit = |text: &str, time| ToGuest::Preedit {
        text: text.to_owned(),
        cursor_begin: 0,
        cursor_end: 0,
        time: Some(time),
    };
    let commit = |text: &str, time| ToGuest::Commit {
        text: text.to_owned(),
        time: Some(time),
    };
    let sent = [
        (50.0, preedit("n", 0.0)),
        (50.0, preedit("ni", 4.0)),
        (50.0, key(42, true, 11.0)),
        (150.0, preedit("ni h", 100.0)),
        // What ends a composition comes as two messages, the second maybe a call later. The next
        // key is as far behind the first.
        (260.0, commit("你", 210.0)),
        (272.0, preedit("", 210.0)),
        (272.0, key(28, true, 230.0)),
    ];
    for (at, message) in &sent {
        linux.receive(*at, message.clone());
    }
    linux.run(f64::INFINITY);
    let (times, out): (Vec<f64>, Vec<ToGuest>) =
        linux.out.into_iter().map(|(at, m)| (at.round(), m)).unzip();
    assert_eq!(times, [50.0, 54.0, 61.0, 150.0, 260.0, 272.0, 280.0]);
    assert_eq!(out, sent.map(|(_, message)| message));
}

#[test]
fn typing_and_the_pointers_way_do_not_hold_each_other_up() {
    let mut linux = Linux::new();
    // A key while a frame's points are still on their way out.
    linux.receive(
        16.0,
        motion(&[point(1.0, 0.0), point(2.0, 8.0), point(3.0, 16.0)]),
    );
    linux.receive(19.0, key(17, true, 19.0));
    // Two that come together, the second one held; the next frame's points go by it.
    linux.receive(24.0, key(17, false, 21.0));
    linux.receive(24.0, key(30, true, 36.0));
    linux.receive(33.0, motion(&[point(4.0, 24.0), point(5.0, 32.0)]));
    linux.run(f64::INFINITY);
    let out: Vec<(f64, &str)> = linux
        .out
        .iter()
        .map(|(at, message)| {
            let kind = match message {
                ToGuest::PointerMotion { .. } => "way",
                _ => "key",
            };
            (at.round(), kind)
        })
        .collect();
    assert_eq!(
        out,
        [
            (16.0, "way"),
            (19.0, "key"),
            (24.0, "way"),
            (24.0, "key"),
            (32.0, "way"),
            (39.0, "key"),
            (40.0, "way"),
            (48.0, "way"),
        ]
    );
}

#[test]
fn a_press_keeps_its_place_between_keys_and_the_pointers_way() {
    let mut linux = Linux::new();
    let sent = [
        key(29, true, 0.0),
        motion(&[point(1.0, 1.0), point(2.0, 9.0)]),
        PRESS,
        key(29, false, 20.0),
    ];
    for message in &sent {
        linux.receive(30.0, message.clone());
    }
    linux.receive(30.0, motion(&[point(3.0, 17.0)]));
    linux.run(f64::INFINITY);
    let places: Vec<usize> = [&sent[0], &PRESS, &sent[3]]
        .iter()
        .filter_map(|wanted| linux.out.iter().position(|(_, message)| message == *wanted))
        .collect();
    assert_eq!(places.len(), 3);
    assert!(places.is_sorted(), "Ctrl is down for the press: {places:?}");
    let ways = |out: &[(f64, ToGuest)]| {
        let is_way = |message: &ToGuest| matches!(message, ToGuest::PointerMotion { .. });
        out.iter().filter(|(_, message)| is_way(message)).count()
    };
    assert_eq!(
        ways(&linux.out[..places[1]]),
        2,
        "the press is where it was"
    );
    assert_eq!(ways(&linux.out), 3);
}

#[test]
fn keys_without_a_time_and_another_windows_go_out_at_once() {
    let mut linux = Linux::new();
    let own = |pressed| ToGuest::Key {
        code: 47,
        pressed,
        time: None,
    };
    linux.receive(0.0, key(30, true, 500.0));
    // What the app presses itself, or an app from before.
    linux.receive(1.0, own(true));
    linux.receive(1.0, own(false));
    // Held for its distance, and what follows without a time stays behind it.
    linux.receive(2.0, key(30, false, 510.0));
    linux.receive(3.0, own(true));
    linux.receive(40.0, ToGuest::KeyboardFocus { id: Some(2) });
    linux.receive(41.0, key(31, true, 520.0));
    // A clock that went back, as a page's that was loaded again.
    linux.receive(42.0, key(31, false, 3.0));
    linux.run(f64::INFINITY);
    let times: Vec<f64> = linux.out.iter().map(|(at, _)| at.round()).collect();
    assert_eq!(times, [0.0, 1.0, 1.0, 10.0, 10.0, 40.0, 41.0, 42.0]);
}

#[test]
fn takes_any_times_of_keys_there_are() {
    let mut linux = Linux::new();
    for time in [f64::MIN, f64::MAX, 0.0, f64::MAX, -5.0, f64::NAN, 5.0] {
        linux.receive(0.0, key(30, true, time));
    }
    linux.run(f64::INFINITY);
    assert_eq!(linux.out.len(), 7);
}

#[test]
fn only_what_the_person_does_waits() {
    assert!(InputQueue::is_input(&PRESS));
    assert!(!InputQueue::is_input(&ToGuest::FrameDone {
        id: 1,
        serial: 1
    }));
    assert!(!InputQueue::is_input(&ToGuest::ClipboardOffer {
        items: Vec::new(),
        files: Vec::new()
    }));
}
