//! What a window's page sends: its input events, checked before any reaches Linux, and the
//! commands of its keyboard shortcuts.

use std::collections::BTreeSet;

use cm_desktop_wire::{
    MAX_BUFFER_SIDE, MAX_POINTER_TRAIL, MAX_TEXT_BYTES, PointerPoint, ToGuest, WindowId,
};
use cm_proto::ApiError;
use serde::Deserialize;
use serde_json::Value;

/// Events in one `desktop_input` call; the page sends what it gathered in one frame.
const MAX_EVENTS: usize = 256;
/// How far outside its surface a pointer may be, in logical pixels (a drag leaves it).
const MAX_POSITION: f64 = 2.0 * MAX_BUFFER_SIDE as f64;
const MAX_SCROLL: f64 = 100_000.0;
/// Pointer buttons: `BTN_LEFT` (0x110) up to the last mouse button.
const BUTTONS: std::ops::RangeInclusive<u32> = 0x110..=0x11f;
/// Linux key codes up to `KEY_MAX`.
const KEYS: std::ops::RangeInclusive<u32> = 1..=0x2ff;

pub(super) const KEY_LEFT_CTRL: u32 = 29;
pub(super) const KEY_RIGHT_CTRL: u32 = 97;
const KEY_LEFT_SHIFT: u32 = 42;
const KEY_V: u32 = 47;
/// With Ctrl (⌘ on a Mac), these copy or cut: C, X, and Insert.
const COPY_KEYS: [u32; 3] = [46, 45, 110];
/// Ctrl, Shift, Alt, Meta on either side, Caps Lock and Fn: held for a shortcut, or for the
/// system's own (⌘Tab), not something done in the window.
const MODIFIERS: [u32; 10] = [29, 97, 42, 54, 56, 100, 125, 126, 58, 464];

/// One input event, in the surface's logical pixels.
#[derive(Debug, Clone, PartialEq, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case", deny_unknown_fields)]
pub(super) enum PageInput {
    PointerMotion {
        id: WindowId,
        x: f64,
        y: f64,
        /// On the page's own clock, in milliseconds.
        time: f64,
        /// The points it passed since the motion before, oldest first.
        #[serde(default)]
        trail: Vec<PointerPoint>,
    },
    PointerLeave {
        id: WindowId,
    },
    PointerButton {
        id: WindowId,
        button: u32,
        pressed: bool,
    },
    Scroll {
        id: WindowId,
        dx: f64,
        dy: f64,
        discrete: bool,
    },
    Key {
        code: u32,
        pressed: bool,
        /// As a motion's; missing for what the page types or lets go of by itself.
        #[serde(default)]
        time: Option<f64>,
    },
    Preedit {
        text: String,
        cursor_begin: i32,
        cursor_end: i32,
        #[serde(default)]
        time: Option<f64>,
    },
    Commit {
        text: String,
        #[serde(default)]
        time: Option<f64>,
    },
}

/// `desktop_window_command`'s `command`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "snake_case")]
pub(crate) enum WindowCommand {
    /// ⌘W: ask Linux to close the window.
    Close,
    /// ⌘M.
    Minimize,
    /// ⌘Q: end the session, with all of its windows.
    Quit,
}

/// The page's `events`, each checked on its own; nothing of a refused batch is sent.
pub(super) fn decode(events: Value) -> Result<Vec<PageInput>, ApiError> {
    let Value::Array(events) = events else {
        return Err(ApiError::invalid_request(
            "desktop input is a list of events",
        ));
    };
    if events.len() > MAX_EVENTS {
        return Err(ApiError::invalid_request(
            "too many desktop input events at once",
        ));
    }
    events
        .into_iter()
        .enumerate()
        .map(|(index, event)| {
            let event: PageInput = serde_json::from_value(event).map_err(|_| refused(index))?;
            event
                .check()
                .map_err(|reason| refused(index).with_param("reason", reason))?;
            Ok(event)
        })
        .collect()
}

/// Names the event, never its contents.
fn refused(index: usize) -> ApiError {
    ApiError::invalid_request("a desktop input event is not valid").with_param("index", index)
}

impl PageInput {
    /// The surface the event is about; keys and composed text go to the focused window.
    pub(super) fn surface(&self) -> Option<WindowId> {
        match self {
            Self::PointerMotion { id, .. }
            | Self::PointerLeave { id }
            | Self::PointerButton { id, .. }
            | Self::Scroll { id, .. } => Some(*id),
            Self::Key { .. } | Self::Preedit { .. } | Self::Commit { .. } => None,
        }
    }

    /// Something the person expects to see the window answer: a deliberate input or a scroll.
    pub(super) fn shows_on_screen(&self) -> bool {
        self.is_deliberate() || matches!(self, Self::Scroll { .. })
    }

    /// A press, a key or typed text: something the person meant, unlike moving the pointer or
    /// holding a modifier.
    pub(super) fn is_deliberate(&self) -> bool {
        match self {
            Self::PointerButton { pressed, .. } => *pressed,
            Self::Key { code, pressed, .. } => *pressed && !MODIFIERS.contains(code),
            Self::Commit { .. } => true,
            _ => false,
        }
    }

    /// The keys that copy or cut, with `down` the keys already held.
    pub(super) fn copies(&self, down: &BTreeSet<u32>) -> bool {
        matches!(self, Self::Key { code, pressed: true, .. } if COPY_KEYS.contains(code))
            && (down.contains(&KEY_LEFT_CTRL) || down.contains(&KEY_RIGHT_CTRL))
    }

    fn check(&self) -> Result<(), &'static str> {
        match self {
            Self::PointerMotion { trail, .. } if trail.len() > MAX_POINTER_TRAIL => {
                Err("trail too long")
            }
            Self::PointerMotion {
                x, y, time, trail, ..
            } => {
                let newest = PointerPoint {
                    x: *x,
                    y: *y,
                    time: *time,
                };
                if trail.iter().chain([&newest]).all(is_point) {
                    Ok(())
                } else {
                    Err("position out of range")
                }
            }
            Self::Scroll { dx, dy, .. } if !is_scroll(*dx) || !is_scroll(*dy) => {
                Err("scroll out of range")
            }
            Self::PointerButton { button, .. } if !BUTTONS.contains(button) => {
                Err("unknown button")
            }
            Self::Key { time, .. } | Self::Preedit { time, .. } | Self::Commit { time, .. }
                if time.is_some_and(|time| !time.is_finite()) =>
            {
                Err("time out of range")
            }
            Self::Key { code, .. } if !KEYS.contains(code) => Err("unknown key"),
            Self::Commit { text, .. } if text.len() > MAX_TEXT_BYTES => Err("text too long"),
            Self::Preedit {
                text,
                cursor_begin,
                cursor_end,
                ..
            } => check_preedit(text, *cursor_begin, *cursor_end),
            _ => Ok(()),
        }
    }

    pub(super) fn into_guest(self) -> ToGuest {
        match self {
            Self::PointerMotion {
                id,
                x,
                y,
                time,
                trail,
            } => ToGuest::PointerMotion {
                id,
                x,
                y,
                time: Some(time),
                trail,
            },
            Self::PointerLeave { id } => ToGuest::PointerLeave { id },
            Self::PointerButton {
                id,
                button,
                pressed,
            } => ToGuest::PointerButton {
                id,
                button,
                pressed,
            },
            Self::Scroll {
                id,
                dx,
                dy,
                discrete,
            } => ToGuest::Scroll {
                id,
                dx,
                dy,
                discrete,
            },
            Self::Key {
                code,
                pressed,
                time,
            } => ToGuest::Key {
                code,
                pressed,
                time,
            },
            Self::Preedit {
                text,
                cursor_begin,
                cursor_end,
                time,
            } => ToGuest::Preedit {
                text,
                cursor_begin,
                cursor_end,
                time,
            },
            Self::Commit { text, time } => ToGuest::Commit { text, time },
        }
    }
}

fn is_position(value: f64) -> bool {
    value.is_finite() && value.abs() <= MAX_POSITION
}

fn is_point(point: &PointerPoint) -> bool {
    is_position(point.x) && is_position(point.y) && point.time.is_finite()
}

fn is_scroll(value: f64) -> bool {
    value.is_finite() && value.abs() <= MAX_SCROLL
}

/// Byte offsets inside the text on character boundaries, or both -1 to hide the caret.
fn check_preedit(text: &str, begin: i32, end: i32) -> Result<(), &'static str> {
    if text.len() > MAX_TEXT_BYTES {
        return Err("text too long");
    }
    if begin == -1 && end == -1 {
        return Ok(());
    }
    let (Ok(begin), Ok(end)) = (usize::try_from(begin), usize::try_from(end)) else {
        return Err("caret out of range");
    };
    if begin > end || !text.is_char_boundary(begin) || !text.is_char_boundary(end) {
        return Err("caret out of range");
    }
    Ok(())
}

/// The keystrokes of a paste: Ctrl+V, or only V while the person holds Ctrl (⌘ on a Mac) so
/// their own Ctrl stays down for the next shortcut. With Shift the app pastes the text alone.
pub(super) fn paste_keys(is_ctrl_down: bool, is_plain: bool) -> Vec<ToGuest> {
    let mut codes = vec![KEY_V];
    if is_plain {
        codes.insert(0, KEY_LEFT_SHIFT);
    }
    if !is_ctrl_down {
        codes.insert(0, KEY_LEFT_CTRL);
    }
    let presses = codes.iter().map(|&code| (code, true));
    let releases = codes.iter().rev().map(|&code| (code, false));
    presses
        .chain(releases)
        .map(|(code, pressed)| ToGuest::Key {
            code,
            pressed,
            time: None,
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    #[test]
    fn decodes_every_kind_of_event() {
        let events = decode(json!([
            {"type": "pointer_motion", "id": 1, "x": 10.5, "y": -3.0, "time": 16.0,
             "trail": [{"x": 9.0, "y": -2.0, "time": 8.0}]},
            {"type": "pointer_leave", "id": 1},
            {"type": "pointer_button", "id": 2, "button": 272, "pressed": true},
            {"type": "scroll", "id": 1, "dx": 0.0, "dy": 12.0, "discrete": true},
            {"type": "key", "code": 30, "pressed": false},
            {"type": "preedit", "text": "にほ", "cursor_begin": 3, "cursor_end": 6},
            {"type": "commit", "text": "日本"},
        ]))
        .unwrap();
        assert_eq!(events.len(), 7);
        assert_eq!(
            events[0].clone().into_guest(),
            ToGuest::PointerMotion {
                id: 1,
                x: 10.5,
                y: -3.0,
                time: Some(16.0),
                trail: vec![PointerPoint {
                    x: 9.0,
                    y: -2.0,
                    time: 8.0
                }],
            }
        );
        assert_eq!(events[2].surface(), Some(2));
        assert_eq!(events[4].surface(), None);
        assert_eq!(
            events[5].clone().into_guest(),
            ToGuest::Preedit {
                text: "にほ".to_owned(),
                cursor_begin: 3,
                cursor_end: 6,
                time: None
            }
        );
    }

    #[test]
    fn hands_on_when_a_key_or_typed_text_was_and_does_without() {
        let when = |event: Value| match decode(json!([event])).unwrap().remove(0).into_guest() {
            ToGuest::Key { time, .. }
            | ToGuest::Preedit { time, .. }
            | ToGuest::Commit { time, .. } => time,
            other => panic!("{other:?}"),
        };
        for event in [
            json!({"type": "key", "code": 30, "pressed": true}),
            json!({"type": "preedit", "text": "に", "cursor_begin": 3, "cursor_end": 3}),
            json!({"type": "commit", "text": "日本"}),
        ] {
            assert_eq!(when(event.clone()), None, "{event}");
            let mut timed = event;
            timed["time"] = json!(1234.5);
            assert_eq!(when(timed.clone()), Some(1234.5), "{timed}");
        }
    }

    #[test]
    fn refuses_a_time_no_clock_says() {
        for time in [f64::INFINITY, f64::NEG_INFINITY, f64::NAN] {
            let time = Some(time);
            for event in [
                PageInput::Key {
                    code: 30,
                    pressed: true,
                    time,
                },
                PageInput::Preedit {
                    text: String::new(),
                    cursor_begin: 0,
                    cursor_end: 0,
                    time,
                },
                PageInput::Commit {
                    text: "a".to_owned(),
                    time,
                },
            ] {
                assert_eq!(event.check(), Err("time out of range"), "{event:?}");
            }
        }
    }

    #[test]
    fn refuses_events_out_of_range() {
        for event in [
            json!({"type": "pointer_motion", "id": 1, "x": 1e9, "y": 0.0, "time": 0.0}),
            json!({"type": "pointer_motion", "id": 1, "x": 0.0, "y": 0.0}),
            json!({"type": "pointer_motion", "id": 1, "x": 0.0, "y": 0.0, "time": 1.0,
                   "trail": [{"x": 0.0, "y": -1e9, "time": 0.0}]}),
            json!({"type": "pointer_motion", "id": 1, "x": 0.0, "y": 0.0, "time": 1.0,
                   "trail": vec![json!({"x": 0.0, "y": 0.0, "time": 0.0}); MAX_POINTER_TRAIL + 1]}),
            json!({"type": "scroll", "id": 1, "dx": 1e9, "dy": 0.0, "discrete": false}),
            json!({"type": "pointer_button", "id": 1, "button": 30, "pressed": true}),
            json!({"type": "key", "code": 0, "pressed": true}),
            json!({"type": "key", "code": 4096, "pressed": true}),
            json!({"type": "preedit", "text": "に", "cursor_begin": 1, "cursor_end": 1}),
            json!({"type": "preedit", "text": "ab", "cursor_begin": 2, "cursor_end": 1}),
            json!({"type": "preedit", "text": "ab", "cursor_begin": -1, "cursor_end": 1}),
            json!({"type": "commit", "text": "a".repeat(MAX_TEXT_BYTES + 1)}),
            json!({"type": "key", "code": 30, "pressed": true, "repeat": true}),
            json!({"type": "key", "code": 30, "pressed": true, "time": "now"}),
            json!({"type": "commit", "text": "a", "time": [1.0]}),
            json!({"type": "launch", "argv": ["sh"]}),
        ] {
            let refused = decode(json!([event.clone()])).unwrap_err();
            assert_eq!(refused.param("index"), Some("0"), "{event}");
        }
        assert!(decode(json!({"type": "key"})).is_err());
        assert!(
            decode(Value::Array(vec![
                json!({"type": "pointer_leave", "id": 1});
                257
            ]))
            .is_err()
        );
    }

    #[test]
    fn hides_the_caret_with_both_offsets_at_minus_one() {
        assert!(check_preedit("abc", -1, -1).is_ok());
        assert!(check_preedit("", 0, 0).is_ok());
    }

    #[test]
    fn counts_presses_keys_and_text_but_not_modifiers_alone_as_deliberate() {
        let events = decode(json!([
            {"type": "pointer_motion", "id": 1, "x": 0.0, "y": 0.0, "time": 0.0},
            {"type": "pointer_button", "id": 1, "button": 272, "pressed": true},
            {"type": "pointer_button", "id": 1, "button": 272, "pressed": false},
            {"type": "key", "code": 30, "pressed": true},
            {"type": "commit", "text": "x"},
            {"type": "key", "code": 29, "pressed": true},
            {"type": "key", "code": 125, "pressed": true},
        ]))
        .unwrap();
        let deliberate: Vec<bool> = events.iter().map(PageInput::is_deliberate).collect();
        assert_eq!(deliberate, [false, true, false, true, true, false, false]);
    }

    #[test]
    fn only_ctrl_with_c_x_or_insert_copies() {
        let key = |code, pressed| PageInput::Key {
            code,
            pressed,
            time: None,
        };
        let ctrl = BTreeSet::from([KEY_LEFT_CTRL]);
        let right = BTreeSet::from([KEY_RIGHT_CTRL]);
        for code in COPY_KEYS {
            assert!(key(code, true).copies(&ctrl) && key(code, true).copies(&right));
            assert!(!key(code, false).copies(&ctrl), "a release");
            assert!(!key(code, true).copies(&BTreeSet::new()), "no Ctrl");
        }
        assert!(!key(KEY_V, true).copies(&ctrl));
        let click = PageInput::PointerButton {
            id: 1,
            button: 0x110,
            pressed: true,
        };
        assert!(!click.copies(&ctrl));
    }

    #[test]
    fn pastes_with_the_persons_own_ctrl_when_held() {
        assert_eq!(paste_keys(false, false).len(), 4);
        assert_eq!(
            paste_keys(true, false),
            [
                ToGuest::Key {
                    code: KEY_V,
                    pressed: true,
                    time: None
                },
                ToGuest::Key {
                    code: KEY_V,
                    pressed: false,
                    time: None
                }
            ]
        );
    }

    #[test]
    fn commands_use_the_contracts_names() {
        for (name, command) in [
            ("close", WindowCommand::Close),
            ("minimize", WindowCommand::Minimize),
            ("quit", WindowCommand::Quit),
        ] {
            assert_eq!(
                serde_json::from_value::<WindowCommand>(json!(name)).unwrap(),
                command
            );
        }
    }
}
