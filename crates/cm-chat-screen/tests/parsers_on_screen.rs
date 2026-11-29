//! The parsers, run on the screen's tail as the app runs them on xterm's, conclude what the
//! app's TypeScript tests expect: at every checkpoint of the mock CLI's session that says what
//! should be read, and on every transcribed real-CLI screen drawn through the terminal.

mod common;

use cm_chat_screen::Screen;
use cm_chat_screen::confirm_dialog::{self, DialogAction, dialog_at_bottom, effort_decision};
use cm_chat_screen::fast_mode::{self, fast_refusals, fast_words};
use cm_chat_screen::image_marker::{self, attached_images};
use cm_chat_screen::mode_footer::{self, ChatMode, parse_mode};
use cm_chat_screen::model_dialog::{self, parse_model_dialog};
use cm_chat_screen::ultracode::{self, UltracodeOutcome, parse_ultracode_outcome};
use common::{Tape, whole, xterm_tail};

fn mode_named(name: &str) -> ChatMode {
    match name {
        "default" => ChatMode::Default,
        "acceptEdits" => ChatMode::AcceptEdits,
        "plan" => ChatMode::Plan,
        "auto" => ChatMode::Auto,
        "bypass" => ChatMode::Bypass,
        other => panic!("no such mode {other:?}"),
    }
}

fn names(screen: &str) -> Vec<String> {
    parse_model_dialog(screen)
        .into_iter()
        .map(|choice| choice.name)
        .collect()
}

#[test]
fn the_parsers_read_the_mock_clis_session_as_it_meant_them() {
    let mut checked = 0;
    let tape = Tape::read("session-80x24");
    tape.play(whole, |_, label, expect, screen| {
        let at = format!("{} at {label:?}", tape.name);
        if let Some(mode) = &expect.mode {
            let tail = screen.tail(mode_footer::TAIL_ROWS);
            assert_eq!(parse_mode(&tail), Some(mode_named(mode)), "{at}");
            checked += 1;
        }
        if let Some(models) = &expect.models {
            assert_eq!(
                &names(&screen.tail(model_dialog::TAIL_ROWS)),
                models,
                "{at}"
            );
            checked += 1;
        }
        if let Some(count) = expect.images_at_least {
            let tail = screen.tail(image_marker::TAIL_ROWS);
            assert!(attached_images(&tail) >= count, "{at}: {tail}");
            checked += 1;
        }
        if let Some(said) = &expect.ultracode {
            let expected = match said.split_once(':') {
                Some(("refused", sentence)) => UltracodeOutcome::Refused {
                    sentence: sentence.to_owned(),
                },
                _ if said == "on" => UltracodeOutcome::On,
                _ => UltracodeOutcome::Off,
            };
            let tail = screen.tail(ultracode::TAIL_ROWS);
            assert_eq!(parse_ultracode_outcome(&tail), Some(expected), "{at}");
            checked += 1;
        }
        let tail = screen.tail(fast_mode::TAIL_ROWS);
        if let Some(fast) = &expect.fast {
            assert_eq!(fast_words(&tail).last(), Some(&(fast == "on")), "{at}");
            checked += 1;
        }
        if let Some(refusal) = &expect.fast_refusal {
            assert_eq!(fast_refusals(&tail).last(), Some(refusal), "{at}");
            checked += 1;
        }
    });
    assert_eq!(checked, 67);
}

/// What the app's TypeScript tests expect each transcribed screen to be read as.
fn check_screen(name: &str, screen: &Screen) -> bool {
    let mode = || parse_mode(&screen.tail(mode_footer::TAIL_ROWS));
    let dialog = || dialog_at_bottom(&screen.tail(confirm_dialog::TAIL_ROWS));
    let decide = |level: &str| dialog().and_then(|rows| effort_decision(&rows, level));
    let first_row = || dialog().and_then(|rows| rows.first().cloned());
    let models = || names(&screen.tail(model_dialog::TAIL_ROWS));
    let outcome = || parse_ultracode_outcome(&screen.tail(ultracode::TAIL_ROWS));
    let refused = |sentence: &str| {
        Some(UltracodeOutcome::Refused {
            sentence: sentence.into(),
        })
    };
    let fast_tail = || screen.tail(fast_mode::TAIL_ROWS);
    match name {
        "mode accept edits" => mode() == Some(ChatMode::AcceptEdits),
        "mode plan" => mode() == Some(ChatMode::Plan),
        "mode auto" => mode() == Some(ChatMode::Auto),
        "mode bypass" => mode() == Some(ChatMode::Bypass),
        "mode manual" | "mode shortcuts" | "mode input mentions plan" => {
            mode() == Some(ChatMode::Default)
        }
        "mode quoted above the box" | "mode menu in place of footer" => mode().is_none(),
        "confirm prompt only" => dialog().is_none() && mode() == Some(ChatMode::Auto),
        "confirm quoted above the box" => dialog().is_none(),
        "confirm effort low" => {
            decide("low") == Some(DialogAction::Confirm)
                && dialog().map(|rows| rows.len()) == Some(6)
        }
        "confirm effort xhigh" => {
            decide("xhigh") == Some(DialogAction::Confirm)
                && decide("low") == Some(DialogAction::Show)
        }
        "confirm wrapped footer" => first_row().as_deref() == Some("Change effort level?"),
        "confirm permission" => {
            first_row().as_deref() == Some("Bash command") && decide("low").is_none()
        }
        "confirm model switch" => {
            dialog().and_then(|rows| confirm_dialog::model_decision(&rows))
                == Some(DialogAction::Show)
        }
        "model dialog older" => models() == ["Opus 5.5", "Fable 5.1", "Sonnet 5.5", "Haiku 5.5"],
        "model dialog newer" => models() == ["Opus 5.5", "Sonnet 5.5", "Fable 5.2", "Haiku 5.5"],
        "ultracode on wrapped" => outcome() == Some(UltracodeOutcome::On),
        "ultracode off wrapped" => outcome() == Some(UltracodeOutcome::Off),
        "ultracode refusal wrapped" => {
            outcome() == refused("Ultracode needs dynamic workflows enabled.")
        }
        "ultracode refusal at the frame" => {
            outcome() == refused("Ultracode isn’t available on this plan")
        }
        "fast words" => fast_words(&fast_tail()) == [false, true],
        "fast refusals" => {
            fast_refusals(&fast_tail()).last().map(String::as_str)
                == Some("Fast mode unavailable: Fast mode has been disabled by your organization")
        }
        "image attached" => attached_images(&screen.tail(image_marker::TAIL_ROWS)) == 1,
        other => panic!("no expectation for {other:?}"),
    }
}

#[test]
fn the_parsers_read_every_transcribed_screen_that_fits_as_the_typescript_tests_expect() {
    let mut met = 0;
    let tape = Tape::read("transcribed-80x24");
    tape.play(whole, |_, label, expect, screen| {
        let name = expect
            .screen
            .as_deref()
            .expect("a transcribed screen's name");
        // Rows wider than the terminal are wrapped by it; streamed screens are not drawn in place.
        if !expect.fits || expect.variant.as_deref() == Some("stream") {
            return;
        }
        assert!(
            check_screen(name, screen),
            "{label:?}:\n{}",
            screen.tail(40)
        );
        met += 1;
        if expect.variant.as_deref() == Some("top") {
            let source: Vec<String> = expect.source.clone().expect("the screen's rows");
            assert_eq!(
                screen.tail(source.len()),
                xterm_tail(&source, source.len()),
                "{label:?}: the tail is the screen as transcribed"
            );
        }
    });
    assert_eq!(met, 32);
}
