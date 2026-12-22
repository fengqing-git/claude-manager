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
