use std::sync::Mutex;

use cm_chat_screen::{Cursor, ScreenRow};
use cm_proto::TtySize;
use cm_remote::api::limits::PHONE_TERMINAL_SCROLLBACK_ROWS;
use tokio::time::Instant;

use super::*;

fn resize(cols: u16, rows: u16) -> ReplayItem {
    ReplayItem::Resize(TtySize { cols, rows }.try_into().unwrap())
}

fn output(bytes: &[u8]) -> ReplayItem {
    ReplayItem::Output(bytes.to_vec())
}

/// A phone's screen as the core makes it from what the stream sent: a `screen`'s parts, then
/// output and size changes in order.
#[derive(Default)]
struct Phone {
    screen: Option<Screen>,
    parts: Vec<u8>,
    next_at: Option<u64>,
}

impl Phone {
    fn apply(&mut self, events: Vec<TerminalEvent>) {
        for event in events {
            match event {
                TerminalEvent::Screen {
                    cols,
                    rows,
                    part,
                    parts,
                    data,
                    ..
                } => {
                    if part == 1 {
                        self.parts.clear();
                    }
                    self.parts.extend(STANDARD.decode(data).unwrap());
                    if part == parts {
                        let mut screen =
                            Screen::with_scrollback(cols, rows, PHONE_TERMINAL_SCROLLBACK_ROWS)
                                .unwrap();
                        screen.feed(&self.parts);
                        self.screen = Some(screen);
                        self.next_at = None;
                    }
                }
                TerminalEvent::Output { at, data, .. } => {
                    let bytes = STANDARD.decode(data).unwrap();
                    if let Some(expected) = self.next_at {
                        assert_eq!(at, expected, "no gap");
                    }
                    self.next_at = Some(at + bytes.len() as u64);
                    self.screen.as_mut().unwrap().feed(&bytes);
                }
                TerminalEvent::Resize { cols, rows, .. } => {
                    self.screen.as_mut().unwrap().resize(cols, rows).unwrap();
                }
                _ => {}
            }
        }
    }
}

/// The screen's rows and cursor, and as much of the scrollback as both keep.
fn seen(screen: &Screen, back: usize) -> (Vec<ScreenRow>, Cursor, bool, bool) {
    let (_, rows) = screen.size();
    let from = screen.scrollback_len() - back;
    (
        screen.rows(from, back + usize::from(rows)),
        screen.cursor(),
        screen.is_bracketed_paste(),
        screen.is_application_cursor(),
    )
}

fn same(copy: &ScreenCopy, phone: &Phone) {
    let phone = phone.screen.as_ref().unwrap();
    let back = copy
        .screen_now()
        .scrollback_len()
        .min(phone.scrollback_len());
    assert_eq!(seen(phone, back), seen(copy.screen_now(), back));
}

fn drain(backlog: &Mutex<Backlog>) -> Vec<TerminalEvent> {
    let mut events = Vec::new();
    let mut now = Instant::now();
    loop {
        let taken = backlog.lock().unwrap().take(now, usize::MAX);
        if taken.is_empty() && backlog.lock().unwrap().output_due().is_none() {
            return events;
        }
        events.extend(taken);
        now += cm_remote::api::limits::TERMINAL_OUTPUT_INTERVAL;
    }
}

const DRAWN: &[u8] = "\x1b[?2004h\x1b[1;31mred\x1b[0m 中文 😀\r\n\x1b]0;title\x07\x1b[2;5Hhere\
\x1b[38;5;100mcolor\x1b[48;2;1;2;3mtrue\x1b[0m\r\n· — 「這」\x1b[?1h\r\nend"
    .as_bytes();

#[tokio::test(start_paused = true)]
async fn a_phone_fed_the_snapshot_and_what_follows_reads_as_the_copy_at_every_cut() {
    for cut in 0..DRAWN.len() {
        let mut copy = ScreenCopy::rebuilt(1, (40, 6), b"", Vec::new(), 0).unwrap();
        let backlog = Mutex::new(Backlog::default());
        let (before, after) = DRAWN.split_at(cut);
        copy.take(vec![output(before)], Some(&backlog));
        drain(&backlog);
        let mut phone = Phone::default();
        phone.apply(copy.screen());
        for piece in after.chunks(3) {
            copy.take(vec![output(piece)], Some(&backlog));
        }
        phone.apply(drain(&backlog));
        same(&copy, &phone);
    }
}

#[tokio::test(start_paused = true)]
async fn keeps_the_start_of_an_unfinished_sequence_for_the_next_output() {
    let mut copy = ScreenCopy::rebuilt(1, (20, 3), b"", Vec::new(), 0).unwrap();
    let backlog = Mutex::new(Backlog::default());
    copy.take(vec![output(b"ab\x1b[3")], Some(&backlog));
    let first = drain(&backlog);
    let TerminalEvent::Output { at, data, .. } = &first[0] else {
        panic!("{first:?}");
    };
    assert_eq!((*at, STANDARD.decode(data).unwrap()), (0, b"ab".to_vec()));
    copy.take(vec![output(b"1mc")], Some(&backlog));
    let next = drain(&backlog);
    let TerminalEvent::Output { at, data, .. } = &next[0] else {
        panic!("{next:?}");
    };
    assert_eq!(
        (*at, STANDARD.decode(data).unwrap()),
        (2, b"\x1b[31mc".to_vec())
    );
}

#[tokio::test(start_paused = true)]
async fn size_changes_go_in_order_and_a_phone_sent_short_gets_a_screen_when_it_grows() {
    let mut copy = ScreenCopy::rebuilt(1, (20, 4), b"", Vec::new(), 0).unwrap();
    let backlog = Mutex::new(Backlog::default());
    let lines: Vec<u8> = (0..50)
        .flat_map(|line| format!("line {line}\r\n").into_bytes())
        .collect();
    copy.take(vec![output(&lines)], Some(&backlog));
    drain(&backlog);
    let mut phone = Phone::default();
    phone.apply(copy.screen());
    assert!(
        !copy.take(
            vec![resize(30, 6), output(b"wider"), resize(25, 3)],
            Some(&backlog)
        ),
        "a phone sent the whole scrollback follows on"
    );
    phone.apply(drain(&backlog));
    same(&copy, &phone);

    copy.is_short = true;
    assert!(copy.take(vec![resize(25, 8)], Some(&backlog)));
    assert!(
        !copy.take(vec![resize(25, 5)], Some(&backlog)),
        "shorter pulls nothing"
    );
}

#[test]
fn a_screen_too_large_for_one_snapshot_leaves_the_oldest_rows_out_and_comes_in_parts() {
    let wide = 400;
    // The screen alone fits; with its scrollback, every cell a color of its own, it does not.
    let mut copy = ScreenCopy::rebuilt(1, (wide, 10), b"", Vec::new(), 0).unwrap();
    let mut colored = Vec::new();
    for line in 0..400 {
        for col in 0..wide {
            colored.extend(format!("\x1b[38;5;{}m{}", (line + col) % 256, col % 10).into_bytes());
        }
    }
    copy.take(vec![output(&colored)], None);
    let parts = copy.screen();
    assert!(copy.is_short);
    let total: usize = parts
        .iter()
        .map(|part| match part {
            TerminalEvent::Screen { data, .. } => STANDARD.decode(data).unwrap().len(),
            other => panic!("{other:?}"),
        })
        .sum();
    assert!(total <= TERMINAL_SNAPSHOT_BYTES, "{total}");
    let count = parts.len();
    assert!(count > 1, "in parts");
    for (part, event) in parts.into_iter().enumerate() {
        let TerminalEvent::Screen {
            part: number,
            parts,
            ..
        } = event
        else {
            unreachable!();
        };
        assert_eq!((number as usize, parts as usize), (part + 1, count));
    }
}

#[test]
fn rebuilds_from_the_logs_base_screen_and_what_followed() {
    let base = b"\x1b[2J\x1b[Hbase\r\n";
    let copy = ScreenCopy::rebuilt(
        3,
        (30, 5),
        base,
        vec![output(b"after"), resize(40, 5)],
        1000,
    )
    .unwrap();
    assert_eq!(copy.generation(), 3);
    assert_eq!(copy.fed, 1000);
    assert_eq!(copy.screen_now().size(), (40, 5));
    assert_eq!(copy.screen_now().tail(5), "base\nafter");
    let modes = copy.modes(true);
    assert!(modes.is_desktop_watching && !modes.is_bracketed_paste);
}
