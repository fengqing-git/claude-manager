//! Pastes with files, drags and drops, and images Linux copies.

use cm_desktop_wire::{FileRef, Role, encode};
use serde_json::json;

use super::{Linux, state, window};
use crate::desktop::engine::*;

fn popup(id: WindowId, parent: WindowId, x: i32, y: i32) -> ToHost {
    ToHost::Window {
        id,
        role: Role::Popup,
        parent: Some(parent),
        x,
        y,
        width: 100,
        height: 50,
    }
}

#[tokio::test(start_paused = true)]
async fn finds_the_surface_under_a_drag_below_the_strip() {
    let mut linux = Linux::new();
    linux.open(1);
    linux
        .engine
        .native_state(1, state(800, 600), Instant::now());
    linux.send(&popup(2, 1, 200, 100)).unwrap();
    linux.effects();
    // The window's content starts with the strip (28 in the test state).
    linux.engine.drag_enter(1, 10.0, 38.0);
    assert_eq!(
        linux.guest(),
        [ToGuest::DragEnter {
            id: 1,
            x: 10.0,
            y: 10.0
        }]
    );
    linux.engine.drag_over(1, 210.0, 28.0 + 110.0);
    assert_eq!(
        linux.guest(),
        [
            ToGuest::DragLeave { id: 1 },
            ToGuest::DragEnter {
                id: 2,
                x: 10.0,
                y: 10.0
            }
        ],
        "onto the popup"
    );
    linux.engine.drag_over(1, 220.0, 140.0);
    assert_eq!(
        linux.guest(),
        [ToGuest::DragMotion {
            id: 2,
            x: 20.0,
            y: 12.0
        }]
    );
    linux.engine.drag_over(1, 10.0, 5.0);
    assert!(linux.guest().is_empty(), "over the strip there is no Linux");
    linux.engine.drag_leave();
    assert_eq!(linux.guest(), [ToGuest::DragLeave { id: 2 }]);
}

#[tokio::test(start_paused = true)]
async fn drops_once_the_files_arrived_or_ends_the_drag_when_they_could_not() {
    let mut linux = Linux::new();
    linux.open(1);
    linux
        .engine
        .native_state(1, state(800, 600), Instant::now());
    linux.effects();
    linux.engine.drag_enter(1, 50.0, 78.0);
    linux.effects();
    let target = linux.engine.drop_at(1, 50.0, 78.0, Instant::now()).unwrap();
    assert!(
        linux.effects().is_empty(),
        "nothing lands before the files are there"
    );
    let files = vec![FileRef::Sent { transfer: 3 }];
    linux.engine.dropped(target, Some(files.clone()));
    assert_eq!(
        linux.guest(),
        [ToGuest::DragDrop {
            id: 1,
            x: 50.0,
            y: 50.0,
            files
        }]
    );
    let target = linux.engine.drop_at(1, 50.0, 78.0, Instant::now()).unwrap();
    linux.effects();
    linux.engine.dropped(target, None);
    assert_eq!(linux.guest(), [ToGuest::DragLeave { id: 1 }]);
    // A window gone meanwhile hears nothing.
    let target = linux.engine.drop_at(1, 50.0, 78.0, Instant::now()).unwrap();
    linux.send(&ToHost::Closed { id: 1 }).unwrap();
    linux.effects();
    linux.engine.dropped(target, Some(Vec::new()));
    assert!(linux.effects().is_empty());
}

#[tokio::test(start_paused = true)]
async fn a_drop_counts_as_the_persons_input() {
    let mut linux = Linux::new();
    linux.open(1);
    linux.engine.focus(1, true);
    linux
        .engine
        .native_state(1, state(800, 600), Instant::now());
    linux.effects();
    linux.engine.drop_at(1, 50.0, 78.0, Instant::now()).unwrap();
    linux.effects();
    linux
        .send(&ToHost::Clipboard {
            text: "x".to_owned(),
        })
        .unwrap();
    assert_eq!(linux.effects(), [Effect::Clipboard("x".to_owned())]);
}

#[tokio::test(start_paused = true)]
async fn copies_an_image_only_as_it_copies_text() {
    let mut linux = Linux::new();
    linux.open(1);
    let image = ToHost::ClipboardImage {
        mime: "image/png".to_owned(),
    };
    let bytes = encode(&image, b"png bytes").unwrap();
    linux.engine.receive_bytes(&bytes, Instant::now()).unwrap();
    assert!(linux.effects().is_empty(), "nobody asked");
    linux.engine.focus(1, true);
    linux
        .input(1, json!([{"type": "key", "code": 46, "pressed": true}]))
        .unwrap();
    linux.effects();
    linux.engine.receive_bytes(&bytes, Instant::now()).unwrap();
    assert_eq!(
        linux.effects(),
        [Effect::ClipboardImage(b"png bytes".to_vec())]
    );
    linux.engine.focus(1, false);
    linux.effects();
    linux.engine.receive_bytes(&bytes, Instant::now()).unwrap();
    assert!(linux.effects().is_empty(), "no window in front");
}

#[tokio::test(start_paused = true)]
async fn pastes_files_with_the_offer() {
    let mut linux = Linux::new();
    linux.open(1);
    let files = vec![
        FileRef::Shared {
            path: "/Users/me/a.png".to_owned(),
        },
        FileRef::Sent { transfer: 1 },
    ];
    linux
        .engine
        .paste(1, Vec::new(), &[], files.clone(), Instant::now())
        .unwrap();
    let offer = encode(
        &ToGuest::ClipboardOffer {
            items: Vec::new(),
            files,
        },
        &[],
    )
    .unwrap();
    assert_eq!(linux.effects()[0], Effect::Encoded(offer));
    let relative = vec![FileRef::Shared {
        path: "a.png".to_owned(),
    }];
    assert!(
        linux
            .engine
            .paste(1, Vec::new(), &[], relative, Instant::now())
            .is_err()
    );
    let _ = window;
}
