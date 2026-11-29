//! Synthetic mouse and keyboard input through CGEvent.
//!
//! Posting events needs the Accessibility permission; without it macOS drops them silently,
//! so every entry point checks first and says so.

mod events;
mod keyboard;
mod keycodes;
mod pointer;

use super::super::{KeyCombo, PlatformError, Point, PointerAction};
use super::system;
use events::Poster;

pub(super) fn cursor() -> Result<Point, PlatformError> {
    events::pointer_location()
}

pub(super) fn pointer(action: &PointerAction) -> Result<(), PlatformError> {
    system::require_accessibility()?;
    pointer::perform(&Poster::new()?, action)
}

pub(super) fn type_text(text: &str) -> Result<(), PlatformError> {
    system::require_accessibility()?;
    keyboard::type_text(&Poster::new()?, text)
}

pub(super) fn press_keys(combo: &KeyCombo, repeat: u32) -> Result<(), PlatformError> {
    system::require_accessibility()?;
    keyboard::press(&Poster::new()?, combo, repeat)
}
