use std::time::Duration;

use tokio::time::{Instant, advance};

use super::*;

const MS: Duration = Duration::from_millis(1);

/// The page's timing of a frame, telling no paint.
fn page(work_ms: u64) -> Option<PageTiming> {
    Some(PageTiming {
        work: MS * work_ms as u32,
        paint: None,
    })
}

fn next_serial(stats: &FrameStats) -> u64 {
    stats.surfaces.get(&1).map_or(1, |surface| {
        let on_their_way = surface.on_their_way.iter().map(|frame| frame.serial);
        let answered = surface.answered.iter().map(|answered| answered.serial);
        on_their_way.chain(answered).max().unwrap_or(0) + 1
    })
}

/// One frame of the toplevel 1: arrives, is handed over 1 ms later and answered `answer_ms`
/// after arriving, with what the page says of its previous frame.
async fn frame(stats: &mut FrameStats, answer_ms: u64, previous_paint: Option<Option<u64>>) {
    let serial = next_serial(stats);
    let previous = stats
        .surfaces
        .get(&1)
        .and_then(|surface| surface.answered.back())
        .map(|answered| answered.serial);
    stats.arrived(
        1,
        (1, serial),
        (4096, 1000),
        Some((Scale::of_frame(2, None), 200, 100)),
        Instant::now(),
    );
    advance(MS).await;
    stats.handed(1, Instant::now());
    advance(MS * (answer_ms as u32 - 1)).await;
    let timing = previous_paint.map(|paint| PageTiming {
        work: MS * 2,
        paint: previous.map(|previous| (previous, paint.map(|ms| MS * ms as u32))),
    });
    stats.answered((1, serial), timing, Instant::now());
}

fn median_ms(histogram: &histogram::Histogram) -> f64 {
    histogram.quantile(0.5).unwrap().as_secs_f64() * 1000.0
}

fn window(stats: &FrameStats) -> &WindowStats {
    &stats.toplevels[&1].stats
}

#[tokio::test(start_paused = true)]
async fn splits_a_frame_into_its_parts() {
    let mut stats = FrameStats::default();
    frame(&mut stats, 5, Some(None)).await;
    advance(MS * 10).await;
    // The second frame arrives 10 ms after the first was answered and tells its paint.
    frame(&mut stats, 5, Some(Some(8))).await;
    let window = window(&stats);
    assert_eq!(window.turn.count(), 1);
    assert!((median_ms(&window.turn) - 10.0).abs() < 0.4);
    assert!((median_ms(&window.shell) - 1.0).abs() < 0.1);
    assert!((median_ms(&window.page) - 4.0).abs() < 0.2);
    assert!((median_ms(&window.work) - 2.0).abs() < 0.1);
    assert!((median_ms(&window.paint) - 8.0).abs() < 0.3);
    // Arrived to answered (5) plus the paint (8).
    assert!((median_ms(&window.drawn) - 13.0).abs() < 0.4);
    assert!((median_ms(&window.gap) - 15.0).abs() < 0.5);
}

#[tokio::test(start_paused = true)]
async fn times_input_until_the_next_frame_is_drawn() {
    let mut stats = FrameStats::default();
    frame(&mut stats, 2, None).await;
    advance(MS * 100).await;
    stats.input(1, Instant::now());
    advance(MS * 10).await;
    frame(&mut stats, 2, Some(Some(1))).await;
    advance(MS * 40).await;
    frame(&mut stats, 2, Some(Some(4))).await;
    // 10 ms to arrive, 2 to be answered, 4 to be drawn.
    assert_eq!(window(&stats).input.count(), 1);
    assert!((median_ms(&window(&stats).input) - 16.0).abs() < 0.5);
}

#[tokio::test(start_paused = true)]
async fn hands_the_input_of_a_replaced_frame_to_the_next() {
    let mut stats = FrameStats::default();
    stats.arrived(1, (1, 900), (1, 1), None, Instant::now());
    stats.answered((1, 900), page(1), Instant::now());
    advance(MS * 300).await;
    let input = Instant::now();
    stats.input(1, input);
    advance(MS * 10).await;
    frame(&mut stats, 2, Some(Some(1))).await;
    advance(MS * 8).await;
    // Answered before the page drew the frame before it: that one was replaced.
    frame(&mut stats, 2, Some(None)).await;
    let replaced_at = Instant::now();
    advance(MS * 8).await;
    frame(&mut stats, 2, Some(Some(3))).await;
    let window = window(&stats);
    assert!(window.summary(1, Instant::now()).contains(" superseded=1 "));
    let expected = replaced_at.duration_since(input) + MS * 3;
    let read = window.input.quantile(0.5).unwrap();
    assert!(read.abs_diff(expected) < MS, "{read:?} vs {expected:?}");
}

#[tokio::test(start_paused = true)]
async fn leaves_out_turns_after_a_rest_and_released_frames() {
    let mut stats = FrameStats::default();
    frame(&mut stats, 2, None).await;
    advance(Duration::from_secs(2)).await;
    frame(&mut stats, 2, Some(None)).await;
    assert_eq!(window(&stats).turn.count(), 0);
    assert_eq!(window(&stats).gap.count(), 0);
    stats.released(1);
    advance(MS * 5).await;
    frame(&mut stats, 2, Some(Some(1))).await;
    assert_eq!(window(&stats).turn.count(), 0);
    assert_eq!(window(&stats).paint.count(), 0);
}

#[tokio::test(start_paused = true)]
async fn forgets_a_toplevel_and_its_popups_when_it_closes() {
    let mut stats = FrameStats::default();
    stats.arrived(1, (1, 1), (1, 1), None, Instant::now());
    stats.arrived(1, (5, 1), (1, 1), None, Instant::now());
    stats.arrived(2, (2, 1), (1, 1), None, Instant::now());
    stats.closed(5, Instant::now());
    assert!(stats.toplevels.contains_key(&1));
    stats.closed(1, Instant::now());
    assert!(!stats.toplevels.contains_key(&1));
    assert_eq!(stats.surfaces.len(), 1);
    stats.finish(Instant::now());
    assert!(stats.toplevels.is_empty() && stats.surfaces.is_empty());
}

#[tokio::test(start_paused = true)]
async fn starts_a_new_period_once_a_line_went_out() {
    let mut stats = FrameStats::default();
    for serial in 0..(31 * 60) {
        stats.arrived(1, (1, serial), (1, 1), None, Instant::now());
        advance(Duration::from_micros(16_667)).await;
    }
    // The line went out at 30 s; the new period holds what came after.
    assert!(window(&stats).gap.count() < 120);
}

#[tokio::test(start_paused = true)]
async fn pairs_answers_with_their_frames_when_two_are_on_their_way() {
    let mut stats = FrameStats::default();
    let size = (4096, 1000);
    // Two frames out at once; the answer to the first lets the third come.
    stats.arrived(1, (1, 1), size, None, Instant::now());
    stats.handed(1, Instant::now());
    advance(MS * 2).await;
    stats.arrived(1, (1, 2), size, None, Instant::now());
    stats.handed(1, Instant::now());
    advance(MS * 3).await;
    stats.answered((1, 1), page(1), Instant::now());
    advance(MS * 4).await;
    stats.answered((1, 2), page(1), Instant::now());
    advance(MS * 6).await;
    stats.arrived(1, (1, 3), size, None, Instant::now());
    let window = window(&stats);
    // Handed at 0 and 2, answered at 5 and 9.
    assert_eq!(window.page.count(), 2);
    assert!((window.page.quantile(0.0).unwrap().as_secs_f64() * 1000.0 - 5.0).abs() < 0.3);
    assert!((window.page.quantile(1.0).unwrap().as_secs_f64() * 1000.0 - 7.0).abs() < 0.3);
    // The third arrived 10 ms after the first answer.
    assert_eq!(window.turn.count(), 1);
    assert!((median_ms(&window.turn) - 10.0).abs() < 0.4);
}

#[tokio::test(start_paused = true)]
async fn pairs_a_paint_with_its_frame_when_answers_cross() {
    let mut stats = FrameStats::default();
    let size = (4096, 1000);
    for serial in [1, 2, 3] {
        stats.arrived(1, (1, serial), size, None, Instant::now());
        stats.handed(1, Instant::now());
    }
    advance(MS * 2).await;
    stats.answered((1, 1), page(1), Instant::now());
    // The answer to 3 overtook the one to 2: it tells of 2, which this side has not seen.
    let told = |serial, ms: u32| {
        Some(PageTiming {
            work: MS,
            paint: Some((serial, Some(MS * ms))),
        })
    };
    stats.answered((1, 3), told(2, 9), Instant::now());
    assert_eq!(window(&stats).paint.count(), 0);
    stats.answered((1, 2), told(1, 4), Instant::now());
    let window = window(&stats);
    assert_eq!(window.paint.count(), 1);
    assert!((median_ms(&window.paint) - 4.0).abs() < 0.2);
}

#[tokio::test(start_paused = true)]
async fn leaves_out_an_input_no_frame_answered_within_a_second() {
    let mut stats = FrameStats::default();
    frame(&mut stats, 2, None).await;
    stats.input(1, Instant::now());
    advance(Duration::from_secs(5)).await;
    frame(&mut stats, 2, Some(Some(1))).await;
    advance(MS * 30).await;
    frame(&mut stats, 2, Some(Some(1))).await;
    let window = window(&stats);
    assert_eq!(window.input.count(), 0);
    assert!(window.summary(1, Instant::now()).contains(" unanswered=1 "));
}

#[tokio::test(start_paused = true)]
async fn writes_the_line_the_documentation_shows() {
    let docs = include_str!("../../../../../../docs/claude-desktop.md");
    let example = docs
        .lines()
        .find_map(|line| line.strip_prefix("desktop frame stats "))
        .expect("docs/claude-desktop.md shows a stats line");
    let keys = |line: &str| -> Vec<String> {
        line.split(' ')
            .map(|token| token.split_once('=').unwrap().0.to_owned())
            .collect()
    };
    let mut stats = FrameStats::default();
    frame(&mut stats, 8, Some(Some(3))).await;
    frame(&mut stats, 8, Some(Some(3))).await;
    let line = window(&stats).summary(1, Instant::now());
    assert_eq!(keys(&line), keys(example));
    assert!(line.split(' ').all(|token| {
        let value = token.split_once('=').unwrap().1;
        value
            .bytes()
            .all(|byte| byte.is_ascii_digit() || b"./x@s-".contains(&byte))
    }));
}

/// A window at 125 % on Windows, as the shell writes it. The daemon's `feedback/desktop_frames.rs`
/// takes this very line: the two keep it alike.
const FRACTIONAL_LINE: &str = "window=3 secs=30 frames=61 busy=1.0s fps=60.0 kib=2 mpx=2.00 \
    size=2560x1550@1.25 late=0 superseded=1 inputs=0 unanswered=0 gap=16.9/16.9 turn=8.1/8.1 \
    shell=- page=- work=- paint=- drawn=- input=-";

#[tokio::test(start_paused = true)]
async fn writes_an_exact_scale_as_the_daemon_takes_it() {
    let start = Instant::now();
    let mut stats = WindowStats::new(start);
    let buffer = (Scale::of_frame(2, Some(150)), 2560, 1550);
    stats.arrived(2048, 2_000_000, Some(buffer), None);
    for _ in 0..60 {
        stats.arrived(2048, 2_000_000, None, Some(Duration::from_micros(16_667)));
        stats.turn.record(MS * 8);
    }
    stats.superseded();
    assert_eq!(
        stats.summary(3, start + Duration::from_secs(30)),
        FRACTIONAL_LINE
    );
}
