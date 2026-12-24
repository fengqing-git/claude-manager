//! What the screen watcher says of each fact, on screens drawn as the CLI draws its live area,
//! and what it does not say while a resize leaves the screen untrusted.

use std::time::Instant;

use cm_chat_proto::PermissionModeId;

use super::cli::{Cli, PLAN, SHORTCUTS, effort_dialog, ms, only, quiet_after, started};
use crate::conversation::{Observation, UltracodeOutcome};
use crate::watch::{Interest, QUIET, ScreenFact, ScreenWatcher};

#[test]
fn leaves_a_dialog_already_open_as_the_watch_starts_to_its_owner() {
    let (mut watcher, mut cli, start) = started(Interest::NONE, SHORTCUTS);
    let open = cli.effort_dialog("low");
    watcher.feed(start, &cli.draw(open));
    watcher.set_interest(start + ms(100), only(ScreenFact::Dialog));
    assert_eq!(watcher.poll(start + ms(100)), [], "someone else's dialog");
    let still = cli.effort_dialog("low");
    assert_eq!(
        quiet_after(&mut watcher, start + ms(200), &cli.draw(still)),
        []
    );
    let closed = cli.prompt("", SHORTCUTS);
    assert_eq!(
        quiet_after(&mut watcher, start + ms(300), &cli.draw(closed)),
        [Observation::Dialog(None)]
    );
    let own = cli.effort_dialog("high");
    assert_eq!(
        quiet_after(&mut watcher, start + ms(400), &cli.draw(own)),
        [Observation::Dialog(effort_dialog("high"))]
    );
    // Wanted again while it is open, it is someone else's again.
    watcher.set_interest(start + ms(500), Interest::NONE);
    watcher.set_interest(start + ms(500), only(ScreenFact::Dialog));
    assert_eq!(watcher.poll(start + ms(500)), []);
}

#[test]
fn counts_the_image_markers_in_the_box() {
    let (mut watcher, mut cli, start) = started(only(ScreenFact::ImageMarkers), SHORTCUTS);
    assert_eq!(watcher.poll(start + QUIET), [Observation::ImageMarkers(0)]);
    let one = cli.prompt("[Image #1] what is this", SHORTCUTS);
    assert_eq!(
        quiet_after(&mut watcher, start + ms(100), &cli.draw(one)),
        [Observation::ImageMarkers(1)]
    );
    let two = cli.prompt("[Image #1] [Image #2] ", SHORTCUTS);
    assert_eq!(
        quiet_after(&mut watcher, start + ms(200), &cli.draw(two)),
        [Observation::ImageMarkers(2)]
    );
}

#[test]
fn says_only_the_outcomes_drawn_after_the_watch_started() {
    let start = Instant::now();
    let mut watcher = ScreenWatcher::new(80, 24).unwrap();
    let mut cli = Cli::new(80);
    let mut bytes = cli.print(&[
        "❯ /effort ultracode on",
        "  ⎿  Ultracode on (this session only): dynamic workflows on every task.",
        "❯ /fast on",
        "  ⎿  Fast mode ON",
    ]);
    let frame = cli.prompt("", SHORTCUTS);
    bytes.extend(cli.draw(frame));
    watcher.feed(start, &bytes);
    let interest = only(ScreenFact::Fast).with(ScreenFact::Ultracode);
    watcher.set_interest(start, interest);
    assert_eq!(
        watcher.poll(start + QUIET),
        [],
        "words from before the watch"
    );
    let mut say = |at: u64, lines: &[&str]| {
        let now = start + ms(at);
        quiet_after(&mut watcher, now, &cli.print(lines))
    };
    assert_eq!(
        say(100, &["  ⎿  Ultracode off. Effort stays xhigh."]),
        [Observation::Ultracode(UltracodeOutcome::Off)]
    );
    assert_eq!(
        say(200, &["  ⎿  Fast mode OFF"]),
        [Observation::Fast(false)]
    );
    assert_eq!(
        say(300, &["  ⎿  Fast mode OFF"]),
        [Observation::Fast(false)],
        "the same words again"
    );
    assert_eq!(
        say(
            400,
            &["  ⎿  Fast mode requires usage credits. Add them in settings."]
        ),
        [Observation::FastRefused(
            "Fast mode requires usage credits.".to_owned()
        )],
        "a refusal, in its first sentence"
    );
    let refusal = "Ultracode needs dynamic workflows enabled in /config.";
    assert_eq!(
        say(500, &[&format!("  ⎿  {refusal}")]),
        [Observation::Ultracode(UltracodeOutcome::Refused(
            refusal.to_owned()
        ))]
    );
    assert_eq!(say(600, &["nothing new"]), []);
}

#[test]
fn says_that_claude_does_not_ask_rather_than_that_it_does() {
    let footer = "  ⏵⏵ don't ask on (shift+tab to cycle) · ← for agents";
    let (mut watcher, _, start) = started(only(ScreenFact::Mode), footer);
    assert_eq!(
        watcher.poll(start + QUIET),
        [Observation::Mode(Some(PermissionModeId::DontAsk))]
    );
}

/// What an untrusted read would conclude: the screen as the watcher keeps it, read whole.
fn raw_mode(bytes: &[u8], resize: (u16, u16)) -> Option<cm_chat_screen::mode_footer::ChatMode> {
    let mut screen = cm_chat_screen::Screen::new(80, 24).expect("a valid size");
    screen.feed(bytes);
    screen.resize(resize.0, resize.1).expect("a valid size");
    cm_chat_screen::mode_footer::parse_mode(&screen.tail(6))
}

#[test]
fn says_nothing_of_the_mode_while_a_resize_leaves_the_footer_old_then_follows_its_redraw() {
    let start = Instant::now();
    let mut watcher = ScreenWatcher::new(80, 24).unwrap();
    let mut cli = Cli::new(80);
    let mut drawn = cli.print(&["an answer the CLI printed once and will not print again"]);
    let frame = cli.prompt("words", SHORTCUTS);
    drawn.extend(cli.draw(frame));
    // The CLI leaves its cursor in the box; a shorter terminal loses the rows under it.
    drawn.extend(b"\x1b[2A");
    watcher.set_interest(start, only(ScreenFact::Mode));
    let mode = |mode| vec![Observation::Mode(Some(mode))];
    assert_eq!(
        quiet_after(&mut watcher, start, &drawn),
        mode(PermissionModeId::Default)
    );
    assert_eq!(watcher.untrusted_reads(), 0);
    let switching = start + ms(100);
    watcher.resize(switching, 60, 2).unwrap();
    assert_ne!(
        raw_mode(&drawn, (60, 2)),
        Some(cm_chat_screen::mode_footer::ChatMode::Default)
    );
    assert_eq!(watcher.poll(switching + ms(1000)), []);
    assert_eq!(watcher.untrusted_reads(), 1, "counted, not said");
    watcher.resize(switching + ms(1000), 60, 20).unwrap();
    assert_eq!(watcher.poll(switching + ms(2000)), [], "still the old rows");
    cli.cols = 60;
    let mut redraw = b"\x1b[2B".to_vec();
    let frame = cli.prompt("words", SHORTCUTS);
    redraw.extend(cli.draw(frame));
    let redrawn = switching + ms(3000);
    assert_eq!(quiet_after(&mut watcher, redrawn, &redraw), [], "as it was");
    let frame = cli.prompt("words", PLAN);
    assert_eq!(
        quiet_after(&mut watcher, redrawn + ms(100), &cli.draw(frame)),
        mode(PermissionModeId::Plan)
    );
}

#[test]
fn says_nothing_of_a_dialog_while_a_resize_leaves_it_old_then_sees_it_close() {
    let (mut watcher, mut cli, start) = started(only(ScreenFact::Dialog), SHORTCUTS);
    assert_eq!(watcher.poll(start + QUIET), [Observation::Dialog(None)]);
    let open = cli.effort_dialog("low");
    let opened = start + ms(100);
    assert_eq!(
        quiet_after(&mut watcher, opened, &cli.draw(open)),
        [Observation::Dialog(effort_dialog("low"))]
    );
    watcher.resize(opened + ms(100), 60, 20).unwrap();
    assert_eq!(watcher.poll(opened + ms(1000)), []);
    cli.cols = 60;
    let again = cli.effort_dialog("low");
    assert_eq!(
        quiet_after(&mut watcher, opened + ms(1100), &cli.draw(again)),
        []
    );
    let closed = cli.prompt("", SHORTCUTS);
    assert_eq!(
        quiet_after(&mut watcher, opened + ms(1200), &cli.draw(closed)),
        [Observation::Dialog(None)]
    );
}
