//! Exact scales: Windows tells Linux one (`scale_120`), and frames drawn at it are checked and
//! shown at it; a Linux from before them, or a Mac, keeps whole scales.

use cm_desktop_wire::{FrameRect, Role, pack_rect};
use serde_json::json;

use super::{Linux, screen};
use crate::desktop::engine::*;

/// A toplevel of `width` × `height` logical pixels.
fn toplevel(id: WindowId, width: u32, height: u32) -> ToHost {
    ToHost::Window {
        id,
        role: Role::Toplevel,
        parent: None,
        x: 0,
        y: 0,
        width,
        height,
    }
}

/// Past a hello from Windows at 125 %, with a toplevel of 2048 × 1240 logical pixels open.
fn at_125_percent() -> Linux {
    let mut linux = Linux::on(screen(2, Some(150)));
    linux.send(&toplevel(1, 2048, 1240)).unwrap();
    linux.effects();
    linux
}

/// A frame of `width` × `height` buffer pixels at `scale` and `scale_120`, with one 2×2
/// rectangle.
fn frame_at(
    serial: u64,
    (scale, scale_120): (u32, Option<u32>),
    width: u32,
    height: u32,
) -> (ToHost, Vec<u8>) {
    let block = pack_rect(&[3; 2 * 2 * 4]);
    let message = ToHost::Frame {
        id: 1,
        serial,
        scale,
        scale_120,
        width,
        height,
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

/// The JSON header of each frame shown, in order.
fn headers(effects: Vec<Effect>) -> Vec<serde_json::Value> {
    effects
        .into_iter()
        .filter_map(|effect| match effect {
            Effect::Frame(_, _, bytes) => {
                let length = u32::from_le_bytes(bytes[..4].try_into().unwrap()) as usize;
                Some(serde_json::from_slice(&bytes[4..4 + length]).unwrap())
            }
            _ => None,
        })
        .collect()
}

#[tokio::test(start_paused = true)]
async fn the_hello_from_windows_carries_the_exact_scale() {
    let mut engine = Engine::new();
    engine.hello(screen(2, Some(150)), false);
    let effects = engine.take_effects();
    let Some(Effect::Guest(hello)) = effects.first() else {
        panic!("no hello: {effects:?}");
    };
    assert!(matches!(
        hello,
        ToGuest::Hello {
            scale: 2,
            scale_120: Some(150),
            ..
        }
    ));
    assert!(hello.validate().is_ok());
    assert_eq!(
        serde_json::to_value(hello).unwrap()["scale_120"],
        json!(150)
    );
}

#[tokio::test(start_paused = true)]
async fn tells_linux_of_an_exact_scale_that_changed_alone() {
    let mut linux = Linux::on(screen(2, Some(150)));
    linux.engine.output(screen(2, Some(150)));
    assert!(linux.guest().is_empty());
    // 125 % to 150 %: the same whole scale, screen and work area.
    let rescaled = screen(2, Some(180));
    linux.engine.output(rescaled);
    assert_eq!(
        linux.guest(),
        [ToGuest::Output {
            scale: 2,
            width: 1440,
            height: 900,
            scale_120: Some(180),
            work_area: Some(rescaled.work_area),
        }]
    );
    linux.engine.output(rescaled);
    assert!(linux.guest().is_empty(), "once");
}

#[tokio::test(start_paused = true)]
async fn bounds_a_frame_by_its_exact_scale() {
    let mut linux = at_125_percent();
    let (message, payload) = frame_at(1, (2, Some(150)), 2560, 1550);
    assert!(linux.send_with(&message, &payload).is_ok());
    // A logical pixel more for rounding: 2049 × 1.25 = 2561.25, rounded up.
    let (message, payload) = frame_at(2, (2, Some(150)), 2562, 1552);
    assert!(linux.send_with(&message, &payload).is_ok());

    for (width, height) in [(2563, 1550), (2560, 1553), (4096, 2480)] {
        let mut linux = at_125_percent();
        let (message, payload) = frame_at(1, (2, Some(150)), width, height);
        assert!(
            matches!(
                linux.send_with(&message, &payload),
                Err(Violation::Rule("a frame larger than its window"))
            ),
            "{width}x{height}"
        );
    }
}

/// A display program from before exact scales ignores the one it was told and renders at the
/// whole scale, as it always did.
#[tokio::test(start_paused = true)]
async fn bounds_a_frame_without_an_exact_scale_by_its_whole_one() {
    let mut linux = at_125_percent();
    let (message, payload) = frame_at(1, (2, None), 4098, 2482);
    assert!(linux.send_with(&message, &payload).is_ok());
    let mut linux = at_125_percent();
    let (message, payload) = frame_at(1, (2, None), 4099, 2482);
    assert!(matches!(
        linux.send_with(&message, &payload),
        Err(Violation::Rule("a frame larger than its window"))
    ));
    let mut linux = at_125_percent();
    let (message, payload) = frame_at(1, (3, None), 30, 30);
    assert!(
        linux.send_with(&message, &payload).is_err(),
        "a whole scale above the one told"
    );
}

#[tokio::test(start_paused = true)]
async fn refuses_an_exact_scale_linux_was_never_told() {
    for exact in [150, 240] {
        let mut linux = Linux::new();
        linux.send(&toplevel(1, 2048, 1240)).unwrap();
        let (message, payload) = frame_at(1, (2, Some(exact)), 2560, 1550);
        assert!(
            matches!(
                linux.send_with(&message, &payload),
                Err(Violation::Rule("a scale Linux was never told"))
            ),
            "{exact}"
        );
    }
}

#[tokio::test(start_paused = true)]
async fn hands_the_page_the_exact_scale_a_frame_was_drawn_at() {
    let mut linux = at_125_percent();
    linux.attach(1);
    let (message, payload) = frame_at(1, (2, Some(150)), 2560, 1550);
    linux.send_with(&message, &payload).unwrap();
    let (message, payload) = frame_at(2, (2, None), 4096, 2480);
    linux.send_with(&message, &payload).unwrap();
    let headers = headers(linux.effects());
    assert_eq!(headers.len(), 2);
    assert_eq!(headers[0]["scale"], json!(1.25));
    assert_eq!(headers[0]["width"], json!(2560));
    assert_eq!(headers[1]["scale"], json!(2), "whole, as before");
}
