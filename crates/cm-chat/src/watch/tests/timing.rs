//! When the screen watcher reads: once the output pauses, or has gone on long enough; at once
//! for what becomes wanted; never for what is not wanted, nor at a size it does not follow.

use std::time::Instant;

use cm_chat_proto::PermissionModeId;
use proptest::prelude::*;

use super::cli::{Cli, PLAN, SHORTCUTS, ms, only, quiet_after, started};
use crate::conversation::Observation;
use crate::watch::{Interest, MAX_WAIT, QUIET, ScreenFact, ScreenWatcher, WatchError};

#[test]
fn reads_once_the_output_has_paused_and_not_before() {
    let (mut watcher, _, start) = started(only(ScreenFact::Mode), PLAN);
    assert_eq!(watcher.poll(start + QUIET - ms(1)), []);
    assert_eq!(watcher.next_poll(), Some(start + QUIET));
    assert_eq!(
        watcher.poll(start + QUIET),
        [Observation::Mode(Some(PermissionModeId::Plan))]
    );
    assert_eq!(watcher.next_poll(), None);
    assert_eq!(watcher.poll(start + ms(5000)), []);
}

#[test]
fn reads_output_that_never_pauses_when_it_has_waited_long_enough() {
    let (mut watcher, mut cli, start) = started(only(ScreenFact::Mode), SHORTCUTS);
    assert_eq!(watcher.poll(start + QUIET).len(), 1);
    let begun = start + ms(1000);
    let mut first = None;
    for tick in 0..40 {
        let now = begun + ms(10 * tick);
        let frame = cli.prompt(&format!("typing {tick}"), PLAN);
        watcher.feed(now, &cli.draw(frame));
        if !watcher.poll(now).is_empty() && first.is_none() {
            first = Some(now);
        }
    }
    assert_eq!(first, Some(begun + MAX_WAIT));
}

#[test]
fn reads_at_once_what_becomes_wanted_on_a_quiet_screen() {
    let (mut watcher, _, start) = started(Interest::NONE, PLAN);
    assert_eq!(watcher.next_poll(), None);
    let later = start + ms(5000);
    watcher.set_interest(later, only(ScreenFact::Mode));
    assert_eq!(watcher.next_poll(), Some(later));
    assert_eq!(
        watcher.poll(later),
        [Observation::Mode(Some(PermissionModeId::Plan))]
    );
}

#[test]
fn says_each_change_once_and_a_fact_wanted_again_anew() {
    let (mut watcher, mut cli, start) = started(only(ScreenFact::Mode), PLAN);
    let mode = |mode| vec![Observation::Mode(Some(mode))];
    assert_eq!(watcher.poll(start + QUIET), mode(PermissionModeId::Plan));
    let same = cli.prompt("", PLAN);
    assert_eq!(
        quiet_after(&mut watcher, start + ms(100), &cli.draw(same)),
        []
    );
    let accept = cli.prompt("", "  ⏵⏵ accept edits on (shift+tab to cycle)");
    let now = start + ms(200);
    assert_eq!(
        quiet_after(&mut watcher, now, &cli.draw(accept)),
        mode(PermissionModeId::AcceptEdits)
    );
    watcher.set_interest(now + ms(100), Interest::NONE);
    watcher.set_interest(now + ms(200), only(ScreenFact::Mode));
    assert_eq!(
        watcher.poll(now + ms(200)),
        mode(PermissionModeId::AcceptEdits)
    );
}

#[test]
fn runs_only_the_parsers_of_what_is_wanted() {
    let (mut watcher, mut cli, start) = started(only(ScreenFact::Mode), SHORTCUTS);
    assert_eq!(watcher.poll(start + QUIET).len(), 1);
    let dialog = cli.effort_dialog("low");
    assert_eq!(
        quiet_after(&mut watcher, start + ms(100), &cli.draw(dialog)),
        [Observation::Mode(None)],
        "the dialog hides the footer; no word of the dialog itself"
    );
    watcher.set_interest(start + ms(200), Interest::NONE);
    let frame = cli.prompt("", PLAN);
    watcher.feed(start + ms(300), &cli.draw(frame));
    assert_eq!(watcher.next_poll(), None);
    assert_eq!(watcher.poll(start + ms(900)), []);
}

#[test]
fn reads_nothing_while_the_terminal_is_larger_than_it_follows() {
    assert_eq!(
        ScreenWatcher::new(401, 24).err(),
        Some(WatchError::TooLarge {
            cols: 401,
            rows: 24
        })
    );
    assert!(matches!(
        ScreenWatcher::new(0, 24),
        Err(WatchError::Size(_))
    ));
    let (mut watcher, mut cli, start) = started(only(ScreenFact::Mode), SHORTCUTS);
    assert_eq!(watcher.poll(start + QUIET).len(), 1);
    assert!(watcher.resize(start + ms(100), 500, 100).is_err());
    let plan = cli.prompt("", PLAN);
    assert_eq!(
        quiet_after(&mut watcher, start + ms(200), &cli.draw(plan)),
        []
    );
    watcher.resize(start + ms(300), 80, 24).unwrap();
    assert_eq!(
        watcher.poll(start + ms(400)),
        [],
        "drawn at a size not followed"
    );
    let plan = cli.prompt("", PLAN);
    assert_eq!(
        quiet_after(&mut watcher, start + ms(500), &cli.draw(plan)),
        [Observation::Mode(Some(PermissionModeId::Plan))]
    );
}

#[test]
fn trusts_a_rebuilt_screen_only_once_the_cli_draws_again() {
    let (mut watcher, mut cli, start) = started(only(ScreenFact::Mode), SHORTCUTS);
    assert_eq!(watcher.poll(start + QUIET).len(), 1);
    let mut snapshot = b"Welcome\r\n\r\n".to_vec();
    snapshot.extend(Cli::new(80).draw(cli.prompt("", PLAN)));
    assert!(watcher.rebuild(start + ms(50), 0, 24, &snapshot).is_err());
    let plan = cli.prompt("", PLAN);
    assert_eq!(
        quiet_after(&mut watcher, start + ms(60), &Cli::new(80).draw(plan)),
        [],
        "a rebuild that failed reads nothing"
    );
    watcher.rebuild(start + ms(100), 80, 24, &snapshot).unwrap();
    assert_eq!(watcher.poll(start + ms(200)), []);
    cli.frame = cli.prompt("", PLAN);
    let plan = cli.prompt("", PLAN);
    assert_eq!(
        quiet_after(&mut watcher, start + ms(300), &cli.draw(plan)),
        [Observation::Mode(Some(PermissionModeId::Plan))]
    );
}

#[derive(Debug, Clone)]
enum Step {
    Feed(Vec<u8>),
    Resize(u16, u16),
    Want(u8),
    Wait(u64),
}

fn step() -> impl Strategy<Value = Step> {
    let terminal_bytes = prop_oneof![
        prop::collection::vec(any::<u8>(), 0..64),
        prop::collection::vec(
            prop::sample::select(vec![
                0x1b, b'[', b'2', b'J', b'K', b'A', b'\r', b'\n', 0xe2, 0x94, 0x80, b'x'
            ]),
            0..64
        ),
    ];
    prop_oneof![
        terminal_bytes.prop_map(Step::Feed),
        (0u16..500, 0u16..300).prop_map(|(cols, rows)| Step::Resize(cols, rows)),
        any::<u8>().prop_map(Step::Want),
        (0u64..400).prop_map(Step::Wait),
    ]
}

proptest! {
    #![proptest_config(ProptestConfig { cases: 128, ..ProptestConfig::default() })]

    #[test]
    fn never_panics_and_says_each_fact_at_most_once_a_poll(steps in prop::collection::vec(step(), 0..40)) {
        let mut now = Instant::now();
        let mut watcher = ScreenWatcher::new(80, 24).unwrap();
        for step in steps {
            match step {
                Step::Feed(bytes) => watcher.feed(now, &bytes),
                Step::Resize(cols, rows) => {
                    let _ = watcher.resize(now, cols, rows);
                }
                Step::Want(bits) => {
                    let interest = ScreenFact::ALL
                        .into_iter()
                        .enumerate()
                        .filter(|(index, _)| bits & (1 << index) != 0)
                        .map(|(_, fact)| fact)
                        .collect();
                    watcher.set_interest(now, interest);
                }
                Step::Wait(milliseconds) => now += ms(milliseconds),
            }
            let said = watcher.poll(now);
            prop_assert!(said.len() <= ScreenFact::ALL.len());
            prop_assert!(watcher.next_poll().is_none_or(|due| due <= now + MAX_WAIT + ms(250)));
        }
    }
}
