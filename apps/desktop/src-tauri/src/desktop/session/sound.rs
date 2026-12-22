//! The app's sound on its way to the page that plays it, and the button in its windows that
//! mutes it. None of it where the engine has no sound: in a linked window, whose sound stays on
//! the computer of the account, and with a Linux from before sound.

use cm_desktop_wire::WindowId;
use cm_model::Language;
use tauri::ipc::{Channel, InvokeResponseBody};
use tokio::time::Instant;

use super::Session;
use crate::desktop::commands::PLATFORM;
use crate::desktop::engine::PageMessage;
use crate::desktop::sound::{Piece, Sound, mute};
use crate::streams::{send_bytes, send_json};

/// What a page draws the button from.
fn message<C>(sound: &Sound<C>, language: Language) -> PageMessage {
    PageMessage::Sound {
        audible: sound.is_audible(),
        muted: sound.is_muted(),
        language: language.as_str(),
        platform: PLATFORM,
    }
}

impl Session {
    /// A page that (re)loaded hears how things are.
    pub(super) fn show_sound(&self, toplevel: WindowId) {
        if self.engine.has_sound()
            && let Some(channel) = self.channels.get(&toplevel)
        {
            send_json(channel, &message(&self.sound, self.page_language()));
        }
    }

    pub(super) fn sound_attached(
        &mut self,
        toplevel: WindowId,
        channel: Channel<InvokeResponseBody>,
    ) {
        if self.engine.has_sound() && self.windows.contains_key(&toplevel) {
            self.sound.attach(toplevel, channel);
            self.tell_linux_of_sound();
        }
    }

    /// The window closed or its page loads again.
    pub(super) fn sound_detached(&mut self, toplevel: WindowId) {
        self.sound.detach(toplevel, self.last_focused);
        self.tell_linux_of_sound();
    }

    pub(super) fn sound_reported(&mut self, toplevel: WindowId, position: u64, delay_ms: u32) {
        self.sound.reported(toplevel, position, delay_ms);
        self.tell_linux_of_sound();
    }

    pub(super) fn sound_muted(&mut self, is_muted: bool) {
        if !self.engine.has_sound() {
            return;
        }
        if self.sound.mute(is_muted) {
            mute::keep(self.key(), is_muted);
            self.tell_linux_of_sound();
        }
        self.tell_pages_of_sound();
    }

    pub(super) fn play(&mut self, piece: Piece) {
        let was_audible = self.sound.is_audible();
        self.sound.prefer(self.last_focused);
        if let Some(channel) = self.sound.route(&piece, Instant::now()) {
            send_bytes(channel, piece.into_bytes());
        }
        if self.sound.is_audible() != was_audible {
            self.tell_pages_of_sound();
        }
    }

    /// None came for a while.
    pub(super) fn sound_is_over(&mut self) {
        self.sound.settle();
        self.tell_pages_of_sound();
    }

    fn tell_linux_of_sound(&mut self) {
        if let Some(wish) = self.sound.news(Instant::now()) {
            self.engine.sound(wish);
        }
    }

    fn tell_pages_of_sound(&self) {
        let message = message(&self.sound, self.page_language());
        for channel in self.channels.values() {
            send_json(channel, &message);
        }
    }
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    #[test]
    fn the_button_shows_that_the_app_sounds_or_is_muted() {
        let mut sound = Sound::new(false);
        sound.attach(1, "a page");
        let said = |sound: &Sound<&str>| serde_json::to_value(message(sound, Language::ZhCn));
        assert_eq!(
            said(&sound).unwrap(),
            json!({"type": "sound", "audible": false, "muted": false, "language": "zh-CN", "platform": PLATFORM})
        );
        sound.route(&Piece::new(0, &[0; 4]), Instant::now());
        assert_eq!(said(&sound).unwrap()["audible"], true);
        sound.mute(true);
        assert_eq!(
            said(&sound).unwrap(),
            json!({"type": "sound", "audible": false, "muted": true, "language": "zh-CN", "platform": PLATFORM})
        );
    }
}
