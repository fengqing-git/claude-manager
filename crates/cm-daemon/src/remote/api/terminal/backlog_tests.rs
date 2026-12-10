use std::time::Duration;

use super::*;

const ROOM: usize = 1024 * 1024;

fn decoded(event: &TerminalEvent) -> (u64, Vec<u8>) {
    match event {
        TerminalEvent::Output { at, data, .. } => (*at, STANDARD.decode(data).unwrap()),
        other => panic!("not output: {other:?}"),
    }
}

fn screen(part: u32) -> TerminalEvent {
    TerminalEvent::Screen {
        generation: 1,
        cols: 80,
        rows: 24,
        part,
        parts: 2,
        data: STANDARD.encode(b"screen"),
    }
}

#[tokio::test(start_paused = true)]
async fn output_goes_once_every_interval_in_pieces_in_order_with_resizes() {
    let mut backlog = Backlog::default();
    let now = Instant::now();
    assert!(!backlog.output(1, 0, b"ab".to_vec()));
    assert!(
        !backlog.output(1, 2, b"cd".to_vec()),
        "joined: it follows on"
    );
    backlog.resize(1, 100, 30);
    assert!(!backlog.output(1, 4, vec![b'x'; TERMINAL_PART_BYTES + 10]));
    assert_eq!(backlog.output_due(), Some(now), "the first goes at once");

    let first = backlog.take(now, ROOM);
    assert_eq!(first.len(), 2);
    assert_eq!(decoded(&first[0]), (0, b"abcd".to_vec()));
    assert_eq!(
        first[1],
        TerminalEvent::Resize {
            generation: 1,
            cols: 100,
            rows: 30
        }
    );
    assert!(
        backlog.take(now, ROOM).is_empty(),
        "the next output waits its turn"
    );
    assert_eq!(backlog.output_due(), Some(now + TERMINAL_OUTPUT_INTERVAL));

    let later = now + TERMINAL_OUTPUT_INTERVAL;
    let second = backlog.take(later, ROOM);
    let (at, bytes) = decoded(&second[0]);
    assert_eq!(
        (at, bytes.len()),
        (4, TERMINAL_PART_BYTES),
        "one piece at most"
    );
    let third = backlog.take(later + TERMINAL_OUTPUT_INTERVAL, ROOM);
    assert_eq!(
        decoded(&third[0]),
        (4 + TERMINAL_PART_BYTES as u64, vec![b'x'; 10])
    );
    assert_eq!(backlog.output_due(), None);
}

#[tokio::test(start_paused = true)]
async fn too_much_waiting_asks_for_a_screen_which_takes_its_place() {
    let mut backlog = Backlog::default();
    backlog.event(TerminalEvent::Relaunching);
    backlog.resize(1, 80, 24);
    assert!(!backlog.output(1, 0, vec![b'a'; TERMINAL_BACKLOG_BYTES]));
    assert!(backlog.output(1, TERMINAL_BACKLOG_BYTES as u64, b"b".to_vec()));
    backlog.screen(vec![screen(1), screen(2)]);
    let taken = backlog.take(Instant::now(), ROOM);
    assert_eq!(taken, [TerminalEvent::Relaunching, screen(1), screen(2)]);
    assert!(!backlog.output(1, 0, b"c".to_vec()), "it counts afresh");
}

#[tokio::test(start_paused = true)]
async fn after_a_resync_the_first_event_is_the_screen() {
    let mut backlog = Backlog::default();
    backlog.output(1, 0, b"old".to_vec());
    backlog.event(TerminalEvent::Desktop { is_watching: true });
    backlog.resync();
    assert!(
        !backlog.output(1, 3, b"new".to_vec()),
        "the screen holds it"
    );
    backlog.resize(1, 90, 20);
    assert!(backlog.take(Instant::now(), ROOM).is_empty());
    assert_eq!(backlog.output_due(), None);
    backlog.screen(vec![screen(1), screen(2)]);
    assert!(!backlog.output(1, 6, b"after".to_vec()));
    let taken = backlog.take(Instant::now(), ROOM);
    assert_eq!(taken[..2], [screen(1), screen(2)]);
    assert_eq!(decoded(&taken[2]), (6, b"after".to_vec()));
}

#[tokio::test(start_paused = true)]
async fn ends_once_what_waits_is_out_and_says_nothing_after() {
    let mut backlog = Backlog::default();
    backlog.output(1, 0, b"last words".to_vec());
    backlog.end(TerminalEndReason::Exited);
    backlog.end(TerminalEndReason::TimeUp);
    assert!(backlog.is_closed());
    let taken = backlog.take(Instant::now(), ROOM);
    assert_eq!(decoded(&taken[0]), (0, b"last words".to_vec()));
    assert_eq!(
        taken[1],
        TerminalEvent::Ended {
            reason: TerminalEndReason::Exited
        }
    );
    backlog.event(TerminalEvent::Relaunching);
    assert!(backlog.take(Instant::now(), ROOM).is_empty());
}

#[tokio::test(start_paused = true)]
async fn a_full_channel_takes_nothing_and_a_nearly_full_one_little() {
    let mut backlog = Backlog::default();
    backlog.screen(vec![screen(1), screen(2)]);
    assert!(backlog.take(Instant::now(), 0).is_empty());
    assert_eq!(backlog.take(Instant::now(), 1), [screen(1)]);
    tokio::time::advance(Duration::from_millis(1)).await;
    assert_eq!(backlog.take(Instant::now(), ROOM), [screen(2)]);
}
