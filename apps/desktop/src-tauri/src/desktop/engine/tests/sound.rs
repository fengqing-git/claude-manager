//! Sound: only between two sides that both know it, and never what ends a session.

use cm_desktop_wire::{MAX_SOUND_BYTES, ToGuest, ToHost, VERSION};

use super::{Linux, screen};
use crate::desktop::engine::*;
use crate::desktop::sound::{Piece, Wish};

const WISH: Wish = Wish {
    wanted: true,
    delay_ms: 80,
};

/// Both sides greeted each other.
fn greeted(takes_sound: bool, linux_has_sound: bool) -> Linux {
    let mut linux = Linux {
        engine: Engine::new(),
    };
    linux.engine.takes_sound = takes_sound;
    linux.engine.hello(screen(2, None), false);
    linux
        .send(&ToHost::Hello {
            version: VERSION,
            app_version: None,
            sound: linux_has_sound,
        })
        .unwrap();
    linux
}

/// This computer's hello.
fn greeting(linux: &mut Linux) -> serde_json::Value {
    serde_json::to_value(&linux.guest()[0]).unwrap()
}

#[tokio::test(start_paused = true)]
async fn passes_between_two_sides_that_know_it() {
    let mut linux = greeted(true, true);
    assert_eq!(greeting(&mut linux)["sound"], true);
    let pcm = [1, 2, 3, 4];
    linux
        .send_with(&ToHost::Sound { position: 960 }, &pcm)
        .unwrap();
    assert_eq!(linux.effects(), [Effect::Sound(Piece::new(960, &pcm))]);
    linux.engine.sound(WISH);
    assert_eq!(
        linux.guest(),
        [ToGuest::Sound {
            wanted: true,
            delay_ms: 80
        }]
    );
}

#[tokio::test(start_paused = true)]
async fn a_linux_from_before_sound_never_hears_of_it() {
    let mut linux = greeted(true, false);
    linux.effects();
    assert!(!linux.engine.has_sound());
    linux.engine.sound(WISH);
    assert!(linux.effects().is_empty());
}

#[tokio::test(start_paused = true)]
async fn a_linked_window_offers_none_and_leaves_out_what_comes_anyway() {
    let mut linux = greeted(false, true);
    assert_eq!(greeting(&mut linux).get("sound"), None);
    assert!(!linux.engine.has_sound());
    linux
        .send_with(&ToHost::Sound { position: 0 }, &[0; 4])
        .unwrap();
    linux.engine.sound(WISH);
    assert!(linux.effects().is_empty());
}

#[tokio::test(start_paused = true)]
async fn a_broken_piece_is_left_out_and_the_session_goes_on() {
    let mut linux = greeted(true, true);
    linux.effects();
    for length in [0, 3, MAX_SOUND_BYTES + 4] {
        linux
            .send_with(&ToHost::Sound { position: 0 }, &vec![0; length])
            .unwrap();
    }
    linux
        .send_with(&ToHost::Sound { position: u64::MAX }, &[0; 4])
        .unwrap();
    assert!(linux.effects().is_empty());
    linux
        .send_with(&ToHost::Sound { position: 0 }, &[0; 4])
        .unwrap();
    assert_eq!(linux.effects().len(), 1);
}
