use cm_desktop_wire::{FrameRect, Role, WorkArea, encode, pack_rect};
use cm_proto::ApiError;
use serde_json::json;

use super::*;
use crate::desktop::input;

mod chooser;
mod host;
mod newest_copy;
mod pages;
mod reopening;
mod safety;
mod scale;
mod sound;
mod transfer;

/// An engine fed bytes as Linux would send them, with time under the test's control.
struct Linux {
    engine: Engine,
}

impl Linux {
    /// Past Linux's hello, with nothing open yet, on a Mac's screen.
    fn new() -> Self {
        Self::on(screen(2, None))
    }

    /// Past Linux's hello on `screen`, with nothing open yet.
    fn on(screen: Screen) -> Self {
        let mut linux = Self {
            engine: Engine::new(),
        };
        linux.engine.hello(screen, false);
        linux
            .send(&ToHost::Hello {
                version: VERSION,
                app_version: Some("1.0.0".to_owned()),
                sound: true,
            })
            .unwrap();
        linux.effects();
        linux
    }

    fn send(&mut self, message: &ToHost) -> Result<(), Violation> {
        self.send_with(message, &[])
    }

    fn send_with(&mut self, message: &ToHost, payload: &[u8]) -> Result<(), Violation> {
        let bytes = encode(message, payload).unwrap();
        self.engine.receive_bytes(&bytes, Instant::now())
    }

    fn effects(&mut self) -> Vec<Effect> {
        self.engine.take_effects()
    }

    fn guest(&mut self) -> Vec<ToGuest> {
        self.effects()
            .into_iter()
            .filter_map(|effect| match effect {
                Effect::Guest(message) => Some(message),
                _ => None,
            })
            .collect()
    }

    fn open(&mut self, id: WindowId) {
        self.send(&window(id, Role::Toplevel, None, 0, 0)).unwrap();
        self.effects();
    }

    fn attach(&mut self, id: WindowId) -> Vec<Effect> {
        assert!(self.engine.attach(id, Instant::now()));
        self.effects()
    }

    fn input(&mut self, toplevel: WindowId, events: serde_json::Value) -> Result<(), ApiError> {
        let events = input::decode(events).unwrap();
        self.engine.input(toplevel, events, Instant::now())
    }
}

/// A 1440 × 900 screen at `scale`, and with `scale_120` (from Windows) at that exactly; the menu
/// bar and the Dock leave 794 of its height.
fn screen(scale: u32, scale_120: Option<u32>) -> Screen {
    Screen {
        scale,
        scale_120,
        width: 1440,
        height: 900,
        work_area: WorkArea {
            width: 1440,
            height: 794,
        },
    }
}

fn window(id: WindowId, role: Role, parent: Option<WindowId>, x: i32, y: i32) -> ToHost {
    ToHost::Window {
        id,
        role,
        parent,
        x,
        y,
        width: 800,
        height: 600,
    }
}

/// A frame of one 2×2 rectangle.
fn frame(id: WindowId, serial: u64) -> (ToHost, Vec<u8>) {
    let block = pack_rect(&[9; 2 * 2 * 4]);
    let message = ToHost::Frame {
        id,
        serial,
        scale: 2,
        scale_120: None,
        width: 4,
        height: 4,
        rects: vec![FrameRect {
            x: 0,
            y: 0,
            width: 2,
            height: 2,
            len: u32::try_from(block.len()).unwrap(),
        }],
    };
    (message, block)
}

fn state(width: u32, height: u32) -> NativeState {
    NativeState {
        width,
        height,
        activated: true,
        maximized: false,
        fullscreen: false,
        top_inset: 28,
        has_buttons: true,
    }
}

#[tokio::test(start_paused = true)]
async fn opens_a_native_window_per_toplevel_and_draws_its_popups_in_its_page() {
    let mut linux = Linux::new();
    linux.send(&window(1, Role::Toplevel, None, 0, 0)).unwrap();
    assert_eq!(
        linux.effects(),
        [
            Effect::Native(
                1,
                Native::Create {
                    width: 800,
                    height: 600,
                    focus: false,
                    awaited: false
                }
            ),
            Effect::Running
        ]
    );
    linux
        .send(&window(2, Role::Popup, Some(1), 10, 20))
        .unwrap();
    linux.send(&window(3, Role::Popup, Some(2), 5, 5)).unwrap();
    assert!(
        linux.effects().is_empty(),
        "nothing for a page that does not listen"
    );
    let attached = linux.attach(1);
    let surfaces: Vec<serde_json::Value> = attached
        .iter()
        .filter_map(|effect| match effect {
            Effect::Page(1, message) => Some(serde_json::to_value(message).unwrap()),
            _ => None,
        })
        .collect();
    assert_eq!(
        surfaces,
        [
            json!({"type": "surface", "id": 1, "role": "toplevel", "parent": null, "x": 0, "y": 0, "width": 800, "height": 600}),
            json!({"type": "surface", "id": 2, "role": "popup", "parent": 1, "x": 10, "y": 20, "width": 800, "height": 600}),
            json!({"type": "surface", "id": 3, "role": "popup", "parent": 2, "x": 15, "y": 25, "width": 800, "height": 600}),
            json!({"type": "focus", "focused": false}),
            json!({"type": "cursor", "shape": "default"}),
        ]
    );
    linux.send(&window(4, Role::Toplevel, None, 0, 0)).unwrap();
    assert_eq!(
        linux.effects(),
        [Effect::Native(
            4,
            Native::Create {
                width: 800,
                height: 600,
                focus: false,
                awaited: false
            }
        )],
        "running only once"
    );
}

#[tokio::test(start_paused = true)]
async fn splits_the_stream_at_any_byte() {
    let mut engine = Engine::new();
    let stream = [
        encode(
            &ToHost::Hello {
                version: VERSION,
                app_version: None,
                sound: false,
            },
            &[],
        )
        .unwrap(),
        encode(&window(7, Role::Toplevel, None, 0, 0), &[]).unwrap(),
    ]
    .concat();
    for byte in stream {
        engine.receive_bytes(&[byte], Instant::now()).unwrap();
    }
    assert_eq!(
        engine.take_effects()[0],
        Effect::Native(
            7,
            Native::Create {
                width: 800,
                height: 600,
                focus: false,
                awaited: false
            }
        )
    );
}

#[tokio::test(start_paused = true)]
async fn refuses_anything_before_hello_and_another_version() {
    let mut engine = Engine::new();
    let bytes = encode(&window(1, Role::Toplevel, None, 0, 0), &[]).unwrap();
    assert!(matches!(
        engine.receive_bytes(&bytes, Instant::now()),
        Err(Violation::Rule(_))
    ));
    let mut engine = Engine::new();
    let hello = ToHost::Hello {
        version: VERSION + 1,
        app_version: None,
        sound: false,
    };
    let bytes = encode(&hello, &[]).unwrap();
    assert!(matches!(
        engine.receive_bytes(&bytes, Instant::now()),
        Err(Violation::Version(_))
    ));
    let mut linux = Linux::new();
    let hello = ToHost::Hello {
        version: VERSION,
        app_version: None,
        sound: false,
    };
    assert!(linux.send(&hello).is_err(), "only one hello");
}

#[tokio::test(start_paused = true)]
async fn takes_claude_desktops_icon_once_per_session() {
    let mut linux = Linux::new();
    let icon = ToHost::AppIcon {
        mime: "image/png".into(),
    };
    linux.send_with(&icon, b"first").unwrap();
    assert_eq!(linux.effects(), [Effect::AppIcon(b"first".to_vec())]);
    linux.send_with(&icon, b"second").unwrap();
    assert!(linux.effects().is_empty(), "a later icon is ignored");
    let svg = ToHost::AppIcon {
        mime: "image/svg+xml".into(),
    };
    assert!(linux.send_with(&svg, b"<svg/>").is_err());
}

#[tokio::test(start_paused = true)]
async fn refuses_frames_linux_cannot_send() {
    let mut linux = Linux::new();
    let (message, payload) = frame(1, 1);
    assert!(
        linux.send_with(&message, &payload).is_err(),
        "unknown window"
    );

    let mut linux = Linux::new();
    linux.open(1);
    let (message, mut payload) = frame(1, 1);
    payload[0] = 0;
    assert!(
        linux.send_with(&message, &payload).is_err(),
        "block of another size"
    );

    let mut linux = Linux::new();
    linux.open(1);
    let (message, payload) = frame(1, 1);
    assert!(
        linux.send_with(&message, &payload[1..]).is_err(),
        "payload length"
    );
    assert!(linux.send_with(&message, &payload).is_ok());
    let (message, payload) = frame(1, 2);
    assert!(linux.send_with(&message, &payload).is_ok(), "two may wait");
    let (message, payload) = frame(1, 3);
    assert!(
        linux.send_with(&message, &payload).is_err(),
        "a third frame before the first was drawn"
    );
}

fn frame_serials(effects: Vec<Effect>) -> Vec<u64> {
    effects
        .into_iter()
        .filter_map(|effect| match effect {
            Effect::Frame(1, 1, bytes) => {
                let length = u32::from_le_bytes(bytes[..4].try_into().unwrap()) as usize;
                let header: serde_json::Value =
                    serde_json::from_slice(&bytes[4..4 + length]).unwrap();
                header["serial"].as_u64()
            }
            _ => None,
        })
        .collect()
}

#[tokio::test(start_paused = true)]
async fn two_frames_wait_at_once_and_each_is_answered_in_turn() {
    let mut linux = Linux::new();
    linux.open(1);
    linux.attach(1);
    for serial in [1, 2] {
        let (message, payload) = frame(1, serial);
        linux.send_with(&message, &payload).unwrap();
    }
    assert_eq!(
        frame_serials(linux.effects()),
        [1, 2],
        "both on their way, in order"
    );
    linux.engine.frame_drawn(1, (1, 1), None, Instant::now());
    assert_eq!(linux.guest(), [ToGuest::FrameDone { id: 1, serial: 1 }]);
    let (message, payload) = frame(1, 3);
    linux.send_with(&message, &payload).unwrap();
    assert_eq!(frame_serials(linux.effects()), [3], "the freed place taken");
    linux.engine.frame_drawn(1, (1, 3), None, Instant::now());
    linux.engine.frame_drawn(1, (1, 2), None, Instant::now());
    assert_eq!(
        linux.guest(),
        [
            ToGuest::FrameDone { id: 1, serial: 3 },
            ToGuest::FrameDone { id: 1, serial: 2 },
        ],
        "each answered once, whatever the page's order"
    );
}

#[tokio::test(start_paused = true)]
async fn holds_two_frames_for_a_loading_page_and_answers_both_when_it_reloads() {
    let mut linux = Linux::new();
    linux.open(1);
    for serial in [1, 2] {
        let (message, payload) = frame(1, serial);
        linux.send_with(&message, &payload).unwrap();
    }
    assert!(linux.effects().is_empty());
    assert_eq!(frame_serials(linux.attach(1)), [1, 2]);
    // The page reloads before drawing them: Linux hears about both, then sends a whole frame.
    linux.engine.detach(1);
    let answers: Vec<ToGuest> = linux
        .attach(1)
        .into_iter()
        .filter_map(|effect| match effect {
            Effect::Guest(message @ ToGuest::FrameDone { .. }) => Some(message),
            _ => None,
        })
        .collect();
    assert_eq!(
        answers,
        [
            ToGuest::FrameDone { id: 1, serial: 1 },
            ToGuest::FrameDone { id: 1, serial: 2 },
        ]
    );
}

/// A frame covering the whole 4×4 buffer.
fn whole_frame(id: WindowId, serial: u64) -> (ToHost, Vec<u8>) {
    let block = pack_rect(&[5; 4 * 4 * 4]);
    let message = ToHost::Frame {
        id,
        serial,
        scale: 2,
        scale_120: None,
        width: 4,
        height: 4,
        rects: vec![FrameRect {
            x: 0,
            y: 0,
            width: 4,
            height: 4,
            len: u32::try_from(block.len()).unwrap(),
        }],
    };
    (message, block)
}

#[tokio::test(start_paused = true)]
async fn a_reloaded_page_gets_no_partial_frame_before_a_whole_one() {
    let mut linux = Linux::new();
    linux.open(1);
    linux.attach(1);
    let (message, payload) = whole_frame(1, 1);
    linux.send_with(&message, &payload).unwrap();
    linux.effects();
    linux.engine.detach(1);
    linux.attach(1);
    // Sent in the second place before Linux saw the configure: part of an empty texture.
    let (message, payload) = frame(1, 2);
    linux.send_with(&message, &payload).unwrap();
    assert_eq!(linux.guest(), [ToGuest::FrameDone { id: 1, serial: 2 }]);
    let (message, payload) = whole_frame(1, 3);
    linux.send_with(&message, &payload).unwrap();
    assert_eq!(frame_serials(linux.effects()), [3]);
    // From then on, parts are shown as usual.
    let (message, payload) = frame(1, 4);
    linux.send_with(&message, &payload).unwrap();
    assert_eq!(frame_serials(linux.effects()), [4]);
}

#[tokio::test(start_paused = true)]
async fn an_abandoned_window_answers_every_frame_it_held() {
    let mut linux = Linux::new();
    linux.open(1);
    linux.attach(1);
    for serial in [1, 2] {
        let (message, payload) = frame(1, serial);
        linux.send_with(&message, &payload).unwrap();
    }
    linux.effects();
    linux.engine.abandon(1);
    let answers: Vec<ToGuest> = linux
        .guest()
        .into_iter()
        .filter(|message| matches!(message, ToGuest::FrameDone { .. }))
        .collect();
    assert_eq!(
        answers,
        [
            ToGuest::FrameDone { id: 1, serial: 1 },
            ToGuest::FrameDone { id: 1, serial: 2 },
        ]
    );
    let (message, payload) = frame(1, 3);
    linux.send_with(&message, &payload).unwrap();
    assert_eq!(linux.guest(), [ToGuest::FrameDone { id: 1, serial: 3 }]);
}

#[tokio::test(start_paused = true)]
async fn the_hello_offers_two_frames_in_flight() {
    let mut engine = Engine::new();
    engine.hello(screen(2, None), false);
    assert!(engine.take_effects().iter().any(|effect| matches!(
        effect,
        Effect::Guest(ToGuest::Hello {
            frames_in_flight: MAX_FRAMES_IN_FLIGHT,
            ..
        })
    )));
}

#[tokio::test(start_paused = true)]
async fn holds_a_frame_until_its_page_listens_and_answers_once_it_is_drawn() {
    let mut linux = Linux::new();
    linux.open(1);
    let (message, payload) = frame(1, 1);
    linux.send_with(&message, &payload).unwrap();
    assert!(linux.effects().is_empty());
    let frames: Vec<Vec<u8>> = linux
        .attach(1)
        .into_iter()
        .filter_map(|effect| match effect {
            Effect::Frame(1, 1, bytes) => Some(bytes),
            _ => None,
        })
        .collect();
    assert_eq!(frames.len(), 1);
    assert!(frames[0].ends_with(&payload));
    linux.engine.frame_drawn(1, (1, 2), None, Instant::now());
    assert!(linux.guest().is_empty(), "not the serial on its way");
    linux.engine.frame_drawn(1, (1, 1), None, Instant::now());
    assert_eq!(linux.guest(), [ToGuest::FrameDone { id: 1, serial: 1 }]);
    linux.engine.frame_drawn(1, (1, 1), None, Instant::now());
    assert!(linux.guest().is_empty(), "answered once");
    let (message, payload) = frame(1, 2);
    linux.send_with(&message, &payload).unwrap();
    assert!(matches!(linux.effects()[..], [Effect::Frame(1, 1, _)]));
}

#[tokio::test(start_paused = true)]
async fn closes_popups_in_the_page_and_toplevels_natively() {
    let mut linux = Linux::new();
    linux.open(1);
    linux.send(&window(2, Role::Popup, Some(1), 0, 0)).unwrap();
    linux.send(&window(3, Role::Popup, Some(2), 0, 0)).unwrap();
    linux.attach(1);
    linux.send(&ToHost::Closed { id: 2 }).unwrap();
    assert_eq!(
        linux.effects(),
        [
            Effect::Page(1, PageMessage::Closed { id: 3 }),
            Effect::Page(1, PageMessage::Closed { id: 2 })
        ]
    );
    linux.send(&ToHost::Closed { id: 2 }).unwrap();
    assert!(linux.effects().is_empty(), "already gone");
    linux.engine.focus(1, true);
    linux.effects();
    linux.send(&ToHost::Closed { id: 1 }).unwrap();
    let effects = linux.effects();
    assert!(effects.contains(&Effect::Native(1, Native::Destroy)));
    assert!(effects.contains(&Effect::Guest(ToGuest::KeyboardFocus { id: None })));
    linux.engine.close_requested(1, Instant::now());
    assert!(linux.effects().is_empty(), "no such window any more");
}

#[tokio::test(start_paused = true)]
async fn cleans_titles_and_limits_before_the_native_window_takes_them() {
    let mut linux = Linux::new();
    linux.open(1);
    linux
        .send(&ToHost::Title {
            id: 1,
            title: "\u{1b}[31mClaude\nchat\t".to_owned(),
        })
        .unwrap();
    linux
        .send(&ToHost::Limits {
            id: 1,
            min_width: 600,
            min_height: 400,
            max_width: 300,
            max_height: 0,
        })
        .unwrap();
    linux
        .send(&ToHost::Title {
            id: 77,
            title: "ignored".to_owned(),
        })
        .unwrap();
    assert_eq!(
        linux.effects(),
        [
            Effect::Native(1, Native::Title("[31mClaude chat".to_owned())),
            Effect::Native(
                1,
                Native::Limits {
                    min: Some((600, 400)),
                    max: None
                }
            )
        ]
    );
}

#[tokio::test(start_paused = true)]
async fn tells_linux_of_a_new_screen_only() {
    let mut linux = Linux::new();
    linux.engine.output(screen(2, None));
    assert!(linux.guest().is_empty());
    let work_area = WorkArea {
        width: 1920,
        height: 1055,
    };
    linux.engine.output(Screen {
        scale: 1,
        scale_120: None,
        width: 1920,
        height: 1080,
        work_area,
    });
    assert_eq!(
        linux.guest(),
        [ToGuest::Output {
            scale: 1,
            width: 1920,
            height: 1080,
            scale_120: None,
            work_area: Some(work_area),
        }]
    );
}

#[tokio::test(start_paused = true)]
async fn tells_linux_of_a_work_area_that_changed_alone() {
    let mut linux = Linux::new();
    // The Dock hides: the same screen, with more of it for windows.
    let work_area = WorkArea {
        width: 1440,
        height: 875,
    };
    let without_dock = Screen {
        work_area,
        ..screen(2, None)
    };
    linux.engine.output(without_dock);
    assert_eq!(
        linux.guest(),
        [ToGuest::Output {
            scale: 2,
            width: 1440,
            height: 900,
            scale_120: None,
            work_area: Some(work_area),
        }]
    );
    linux.engine.output(without_dock);
    assert!(linux.guest().is_empty(), "once");
}

#[tokio::test(start_paused = true)]
async fn never_panics_on_arbitrary_bytes() {
    // A small deterministic generator: the crate has no property-testing dependency.
    let mut seed: u64 = 0x2545_f491_4f6c_dd1d;
    let mut next = || {
        seed ^= seed << 13;
        seed ^= seed >> 7;
        seed ^= seed << 17;
        seed
    };
    let hello = encode(
        &ToHost::Hello {
            version: VERSION,
            app_version: None,
            sound: false,
        },
        &[],
    )
    .unwrap();
    for _ in 0..2000 {
        let mut engine = Engine::new();
        engine.receive_bytes(&hello, Instant::now()).unwrap();
        let length = usize::try_from(next() % 64).unwrap();
        let mut bytes: Vec<u8> = (0..length).map(|_| next().to_le_bytes()[0]).collect();
        if next() % 2 == 0 {
            // A plausible prefix makes the decoder look further.
            let header = br#"{"type":"window","id":1,"role":"popup","parent":1,"x":0,"y":0,"width":1,"height":1}"#;
            let mut framed = Vec::new();
            framed.extend_from_slice(&u32::try_from(header.len()).unwrap().to_le_bytes());
            framed.extend_from_slice(&0u32.to_le_bytes());
            framed.extend_from_slice(header);
            bytes.splice(0..0, framed);
        }
        let _ = engine.receive_bytes(&bytes, Instant::now());
    }
}
