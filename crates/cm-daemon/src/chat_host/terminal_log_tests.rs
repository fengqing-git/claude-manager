use super::*;
use crate::chat_host::test_sessions::{Given, SIZES, reads, session, size};

/// The log after `given`, checking the limit and what each read hands on as it goes.
fn recorded(log: &mut TerminalLog, given: &[Given]) -> Vec<Given> {
    let mut live = Vec::new();
    for item in given {
        match item {
            Given::Output(bytes) => {
                let next = log.next();
                let recorded = log.record_output(bytes);
                assert_eq!(recorded.from, next);
                assert!(std::str::from_utf8(&recorded.bytes).is_ok(), "{recorded:?}");
                live.push(Given::Output(recorded.bytes.into_owned()));
            }
            Given::Resize(size) => {
                if log.record_resize(*size) {
                    live.push(Given::Resize(*size));
                }
            }
        }
        assert!(log.held <= log.limit, "{} > {}", log.held, log.limit);
    }
    live
}

fn apply(screen: &mut BaseScreen, items: &[ReplayItem]) {
    for item in items {
        match item {
            ReplayItem::Output(bytes) => screen.feed(bytes),
            ReplayItem::Resize(size) => screen.resize(*size),
        }
    }
}

/// The screen a window shows after the replay, in a fresh terminal.
fn replayed(replay: &Replay) -> BaseScreen {
    let Some(ReplayItem::Resize(first)) = replay.items.first() else {
        panic!("a replay starts with the size: {:?}", replay.items.first());
    };
    let mut screen = BaseScreen::new(*first);
    apply(&mut screen, &replay.items[1..]);
    screen
}

/// What the whole output, fed as it came, drew.
fn whole(initial: TerminalSize, given: &[Given]) -> BaseScreen {
    let mut screen = BaseScreen::new(initial);
    for item in given {
        match item {
            Given::Output(bytes) => screen.feed(bytes),
            Given::Resize(size) => screen.resize(*size),
        }
    }
    screen
}

/// The same screen: cells with their attributes, scrollback, cursor and modes, and also which
/// rows wrapped into the next. A snapshot loses that last part for rows the screen has grown
/// wider than since they wrapped (vt100 counts a row as wrapped only while it is full).
fn assert_same_screen(found: &BaseScreen, expected: &BaseScreen, context: &str) {
    assert_same_look(found, expected, context);
    assert_same_snapshot(found.snapshot(), expected.snapshot(), context);
}

/// The same screen, wrapping aside: drawn again wider than any row, no row is full, so none
/// counts as wrapped, and what is left is what each cell shows.
fn assert_same_look(found: &BaseScreen, expected: &BaseScreen, context: &str) {
    assert_eq!(found.text(), expected.text(), "{context}");
    let widened = |screen: &BaseScreen| {
        let mut wide = BaseScreen::new(screen.size());
        wide.feed(&screen.snapshot());
        wide.resize(size(200, screen.size().rows()));
        wide.snapshot()
    };
    assert_same_snapshot(widened(found), widened(expected), context);
}

fn assert_same_snapshot(found: Vec<u8>, expected: Vec<u8>, context: &str) {
    if found != expected {
        let at = found
            .iter()
            .zip(&expected)
            .position(|(one, other)| one != other)
            .unwrap_or(found.len().min(expected.len()));
        let around = |bytes: &[u8]| {
            String::from_utf8_lossy(&bytes[at.saturating_sub(80)..(at + 80).min(bytes.len())])
                .into_owned()
        };
        panic!(
            "{context}: snapshots differ at byte {at} of {} and {}\n found: {:?}\n wanted: {:?}",
            found.len(),
            expected.len(),
            around(&found),
            around(&expected)
        );
    }
}

fn assert_pieces_end_between_characters(replay: &Replay) {
    for item in &replay.items {
        if let ReplayItem::Output(bytes) = item {
            assert!(!bytes.is_empty() && bytes.len() <= MAX_CHUNK);
            assert!(std::str::from_utf8(bytes).is_ok(), "{bytes:?}");
        }
    }
}

/// Output pieces joined and empty ones left out, to compare what two lists draw.
fn joined(items: impl IntoIterator<Item = ReplayItem>) -> Vec<ReplayItem> {
    let mut joined: Vec<ReplayItem> = Vec::new();
    for item in items {
        match (joined.last_mut(), item) {
            (_, ReplayItem::Output(bytes)) if bytes.is_empty() => {}
            (Some(ReplayItem::Output(last)), ReplayItem::Output(bytes)) => {
                last.extend_from_slice(&bytes);
            }
            (_, item) => joined.push(item),
        }
    }
    joined
}

fn as_items(given: &[Given]) -> impl Iterator<Item = ReplayItem> + '_ {
    given.iter().map(|item| match item {
        Given::Output(bytes) => ReplayItem::Output(bytes.clone()),
        Given::Resize(size) => ReplayItem::Resize(*size),
    })
}

#[test]
fn replays_exactly_what_was_recorded_while_nothing_was_folded() {
    let initial = size(40, 10);
    let given = reads(&session(7, 300, true), 3, 9);
    let mut log = TerminalLog::new(initial);
    let live = recorded(&mut log, &given);
    let replay = log.replay(None);
    assert_eq!((replay.from, replay.snapshot), (0, 0));
    assert_eq!(replay.next, log.next());
    assert_pieces_end_between_characters(&replay);
    let expected = std::iter::once(ReplayItem::Resize(initial)).chain(as_items(&live));
    assert_eq!(joined(replay.items.clone()), joined(expected));

    // From where a live window was after some output: what followed, after the size there.
    let mut at = 0;
    let mut size_there = initial;
    let mut compared = 0;
    for (index, item) in live.iter().enumerate() {
        match item {
            Given::Output(bytes) => at += bytes.len() as u64,
            Given::Resize(size) => size_there = *size,
        }
        if index % 3 != 0 || !matches!(item, Given::Output(bytes) if !bytes.is_empty()) {
            continue;
        }
        let replay = log.replay(Some(at));
        assert_eq!((replay.from, replay.snapshot), (at, 0));
        let expected =
            std::iter::once(ReplayItem::Resize(size_there)).chain(as_items(&live[index + 1..]));
        assert_eq!(joined(replay.items), joined(expected), "after {at}");
        compared += 1;
    }
    assert!(compared > 50, "{compared}");
}

#[test]
fn holds_back_a_character_a_read_cut_short() {
    let mut log = TerminalLog::new(size(20, 2));
    let first = log.record_output(b"a\xe4\xb8");
    assert_eq!((first.from, first.bytes.as_ref()), (0, &b"a"[..]));
    assert_eq!(log.next(), 1);
    assert!(log.record_output(b"").bytes.is_empty());
    let second = log.record_output(b"\xad b");
    assert_eq!(second.from, 1);
    assert_eq!(second.bytes.as_ref(), "中 b".as_bytes());
    let replay = log.replay(None);
    assert_eq!(
        joined(replay.items),
        [
            ReplayItem::Resize(size(20, 2)),
            ReplayItem::Output("a中 b".as_bytes().to_vec())
        ]
    );
    // Bytes that start no character are not held.
    assert_eq!(log.record_output(b"\xff\x80").bytes.as_ref(), b"\xff\x80");
}

#[test]
fn ignores_a_resize_to_the_size_it_has() {
    let mut log = TerminalLog::new(size(80, 24));
    assert!(!log.record_resize(size(80, 24)));
    assert!(log.record_resize(size(100, 30)));
    assert!(!log.record_resize(size(100, 30)));
    assert_eq!(log.size(), size(100, 30));
    assert_eq!(log.replay(None).items.len(), 2);
}

#[test]
fn past_the_limit_the_replay_draws_what_the_whole_output_drew() {
    for (seed, largest) in [(1, 1), (2, 7), (3, 64), (4, 4096), (5, 3)] {
        for is_resized in [false, true] {
            let initial = size(40, 10);
            let given = reads(&session(seed, 500, is_resized), seed + 100, largest);
            let mut log = TerminalLog::with_limit(initial, 4096);
            recorded(&mut log, &given);
            let replay = log.replay(None);
            let context = format!("seed {seed}, reads of {largest}, resized {is_resized}");
            assert!(log.first() > 0 && replay.snapshot > 0, "{context}");
            assert_eq!(replay.from, log.first());
            assert_pieces_end_between_characters(&replay);
            let (found, expected) = (replayed(&replay), whole(initial, &given));
            if is_resized {
                assert_same_look(&found, &expected, &context);
            } else {
                assert_same_screen(&found, &expected, &context);
            }
        }
    }
}

#[test]
fn a_window_that_has_the_output_up_to_after_is_given_what_follows() {
    for is_resized in [false, true] {
        a_window_that_left_is_given_what_follows(is_resized);
    }
}

fn a_window_that_left_is_given_what_follows(is_resized: bool) {
    let initial = size(30, 8);
    let mut given = reads(&session(11, 400, is_resized), 12, 40);
    given.push(Given::Output(b"the end".to_vec()));
    let expected = whole(initial, &given);
    let same = if is_resized {
        assert_same_look
    } else {
        assert_same_screen
    };
    let stops = [5, 60, 200, given.len() - 30, given.len() - 1];
    for stop in stops {
        let mut log = TerminalLog::with_limit(initial, 2048);
        let mut window = BaseScreen::new(initial);
        let mut kept_up_to = 0;
        let mut is_watching = true;
        for (index, item) in given.iter().enumerate() {
            let live = recorded(&mut log, std::slice::from_ref(item));
            if !is_watching {
                continue;
            }
            apply(&mut window, &as_items(&live).collect::<Vec<_>>());
            kept_up_to = log.next();
            // The window leaves after output it was shown, not after a resize at the same
            // position: those are given again.
            let is_shown = matches!(live.as_slice(), [Given::Output(bytes)] if !bytes.is_empty());
            is_watching = index < stop || !is_shown;
        }
        assert!(!is_watching, "left at {stop}");
        let replay = log.replay(Some(kept_up_to));
        assert_pieces_end_between_characters(&replay);
        let context = format!(
            "left at {stop}, after {kept_up_to}, first {}, resized {is_resized}",
            log.first()
        );
        if kept_up_to >= log.first() {
            assert_eq!((replay.from, replay.snapshot), (kept_up_to, 0), "{context}");
            apply(&mut window, &replay.items);
            assert_same_screen(&window, &expected, &context);
        } else {
            assert_eq!(replay.from, log.first(), "{context}");
            assert!(replay.snapshot > 0, "{context}");
            same(&replayed(&replay), &expected, &context);
        }
    }
}

#[test]
fn an_after_past_the_output_starts_afresh() {
    let mut log = TerminalLog::new(size(20, 4));
    log.record_output(b"hello");
    let replay = log.replay(Some(99));
    assert_eq!((replay.from, replay.next, replay.snapshot), (0, 5, 0));
    assert_eq!(
        joined(replay.items),
        [
            ReplayItem::Resize(size(20, 4)),
            ReplayItem::Output(b"hello".to_vec())
        ]
    );
}

#[test]
fn does_not_fold_the_start_of_a_sequence_the_kept_output_finishes() {
    let initial = size(20, 4);
    // Entries of 16 bytes; the limit is reached inside each sequence.
    let given: Vec<Given> = [
        &b"0123456789abcdef0123456789abcdef"[..],
        b"text\x1b[38;5",
        b";100mcolored\x1b]0;a title long",
        b"er than an entry\x07after\x1b[",
        b"1mbold",
        b"0123456789abcdef0123456789abcdef",
    ]
    .iter()
    .map(|bytes| Given::Output(bytes.to_vec()))
    .collect();
    for limit in [64, 100, 128, 200] {
        let mut log = TerminalLog::with_limit(initial, limit);
        recorded(&mut log, &given);
        let replay = log.replay(None);
        let context = format!("limit {limit}");
        assert!(replay.snapshot > 0, "{context}");
        assert_same_screen(&replayed(&replay), &whole(initial, &given), &context);
    }
}

#[test]
fn many_small_reads_and_resizes_stay_within_the_limit() {
    let initial = size(40, 10);
    let mut given = Vec::new();
    for turn in 0..20_000 {
        given.push(Given::Output(vec![b"ab\r\n"[turn % 4]]));
        if turn % 4 == 0 {
            let (cols, rows) = SIZES[turn / 4 % SIZES.len()];
            given.push(Given::Resize(size(cols, rows)));
        }
    }
    let mut log = TerminalLog::with_limit(initial, 16 * 1024);
    recorded(&mut log, &given);
    assert!(log.entries.len() * ENTRY_COST <= 16 * 1024);
    assert_same_look(
        &replayed(&log.replay(None)),
        &whole(initial, &given),
        "small reads",
    );
}

#[test]
fn keeps_two_mebibytes_by_default() {
    let mut log = TerminalLog::new(size(80, 24));
    let line = "0123456789 abcdefghij 中文 😀\r\n".repeat(64);
    while log.next() < 3 * LIMIT_BYTES as u64 {
        log.record_output(line.as_bytes());
        assert!(log.held <= LIMIT_BYTES);
    }
    assert!(log.next() - log.first() > (LIMIT_BYTES - MAX_CHUNK - 64 * ENTRY_COST) as u64);
    assert!(log.entries.iter().all(|entry| match &entry.kind {
        Kind::Output(bytes) => bytes.len() <= MAX_CHUNK + 16,
        Kind::Resize(_) => true,
    }));
}
