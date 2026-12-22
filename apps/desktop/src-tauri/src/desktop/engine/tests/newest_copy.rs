//! Which copy a paste is: Linux's own, by the keystroke alone, or this computer's.

use cm_desktop_wire::ClipboardItem;
use serde_json::json;

use super::Linux;
use crate::desktop::engine::*;

/// A focused window whose person just pressed a key.
fn linux() -> Linux {
    let mut linux = Linux::new();
    linux.open(1);
    linux.engine.focus(1, true);
    press(&mut linux);
    linux
}

fn press(linux: &mut Linux) {
    let c = json!([{"type": "key", "code": 46, "pressed": true},
                   {"type": "key", "code": 46, "pressed": false}]);
    linux.input(1, c).unwrap();
    linux.effects();
}

/// The person copies in Linux with this computer's clipboard at `before`; the copy leaves it
/// at `after`.
fn copy(linux: &mut Linux, before: i64, after: i64) {
    press(linux);
    let text = "bold".to_owned();
    linux
        .send(&ToHost::Clipboard { text: text.clone() })
        .unwrap();
    assert_eq!(linux.effects(), [Effect::Clipboard(text)]);
    linux.engine.clipboard_is_at(Some(before));
    linux.engine.clipboard_is_at(Some(after));
}

/// This computer's clipboard, sent for a paste.
fn paste_from_here(linux: &mut Linux) {
    let text = ClipboardItem {
        mime: "text/plain;charset=utf-8".to_owned(),
        len: 2,
    };
    linux
        .engine
        .paste(1, vec![text], b"hi", Vec::new(), Instant::now())
        .unwrap();
    linux.effects();
}

fn keys(codes: &[(u32, bool)]) -> Vec<ToGuest> {
    codes
        .iter()
        .map(|&(code, pressed)| ToGuest::Key {
            code,
            pressed,
            time: None,
        })
        .collect()
}

/// Whether the paste was Linux's own copy; then the keystroke alone went out.
fn pastes_its_own(linux: &mut Linux, change: Option<i64>) -> bool {
    let is_own = linux
        .engine
        .paste_own_copy(1, change, false, Instant::now())
        .unwrap();
    let ctrl_v = keys(&[(29, true), (47, true), (47, false), (29, false)]);
    let sent = linux.guest();
    assert_eq!(sent, if is_own { ctrl_v } else { Vec::new() });
    is_own
}

#[tokio::test(start_paused = true)]
async fn what_was_copied_in_the_same_linux_is_pasted_by_the_keystroke_alone() {
    let mut linux = linux();
    assert!(!pastes_its_own(&mut linux, Some(6)), "nothing copied yet");
    copy(&mut linux, 6, 7);
    assert!(pastes_its_own(&mut linux, Some(7)));
    assert!(pastes_its_own(&mut linux, Some(7)), "again");
}

#[tokio::test(start_paused = true)]
async fn a_copy_that_stays_off_this_computers_clipboard_is_still_the_newest() {
    let mut linux = linux();
    copy(&mut linux, 6, 6);
    assert!(pastes_its_own(&mut linux, Some(6)));
}

#[tokio::test(start_paused = true)]
async fn whatever_was_copied_on_this_computer_since_is_what_a_paste_sends() {
    let mut linux = linux();
    copy(&mut linux, 6, 7);
    assert!(!pastes_its_own(&mut linux, Some(8)));
    assert!(!pastes_its_own(&mut linux, None), "it does not say");
    linux.engine.clipboard_is_at(None);
    assert!(!pastes_its_own(&mut linux, None), "it never says");
}

#[tokio::test(start_paused = true)]
async fn shift_pastes_the_text_alone_and_leaves_linux_its_copy() {
    let mut linux = linux();
    copy(&mut linux, 6, 7);
    let is_own = linux
        .engine
        .paste_own_copy(1, Some(7), true, Instant::now())
        .unwrap();
    assert!(is_own);
    let ctrl_shift_v = [
        (29, true),
        (42, true),
        (47, true),
        (47, false),
        (42, false),
        (29, false),
    ];
    assert_eq!(linux.guest(), keys(&ctrl_shift_v));
    assert!(pastes_its_own(&mut linux, Some(7)));
}

#[tokio::test(start_paused = true)]
async fn what_is_pasted_from_here_takes_the_place_of_linuxs_copy() {
    let mut linux = linux();
    copy(&mut linux, 6, 7);
    paste_from_here(&mut linux);
    assert!(!pastes_its_own(&mut linux, Some(7)));
    copy(&mut linux, 7, 9);
    assert!(pastes_its_own(&mut linux, Some(9)), "a new one");
}

#[tokio::test(start_paused = true)]
async fn a_copy_that_crossed_a_paste_from_here_is_not_what_linux_has() {
    let mut linux = linux();
    paste_from_here(&mut linux);
    let text = "bold".to_owned();
    linux.send(&ToHost::Clipboard { text }).unwrap();
    assert_eq!(linux.effects().len(), 1, "it still comes to this computer");
    linux.engine.clipboard_is_at(Some(7));
    assert!(!pastes_its_own(&mut linux, Some(7)));
}

#[tokio::test(start_paused = true)]
async fn a_copy_the_person_did_not_make_is_never_what_a_paste_means() {
    let mut linux = linux();
    copy(&mut linux, 6, 7);
    tokio::time::advance(Duration::from_secs(11)).await;
    let text = "not theirs".to_owned();
    linux.send(&ToHost::Clipboard { text }).unwrap();
    assert!(linux.effects().is_empty());
    assert!(!pastes_its_own(&mut linux, Some(7)));
}

#[tokio::test(start_paused = true)]
async fn an_app_that_closed_its_windows_has_nothing_left_to_paste() {
    let mut linux = linux();
    copy(&mut linux, 6, 7);
    linux.send(&ToHost::Closed { id: 1 }).unwrap();
    linux.open(2);
    let mut paste = |toplevel| {
        linux
            .engine
            .paste_own_copy(toplevel, Some(7), false, Instant::now())
    };
    assert!(!paste(2).unwrap());
    assert!(paste(1).is_err(), "a window that is gone");
}
