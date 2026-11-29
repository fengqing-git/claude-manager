//! Creating and posting CGEvents into the HID stream, as if from real hardware.

#![allow(unsafe_code)]

use std::thread;
use std::time::Duration;

use objc2_core_foundation::{CFRetained, CGPoint};
use objc2_core_graphics::{
    CGEvent, CGEventField, CGEventFlags, CGEventSource, CGEventSourceStateID, CGEventTapLocation,
    CGEventType, CGMouseButton, CGScrollEventUnit,
};

use super::super::super::{Modifiers, PlatformError, Point};
use super::keycodes::{self, KeyKind};

/// Most UTF-16 units one keyboard event carries.
pub(super) const MAX_TEXT_UNITS: usize = 20;

pub(super) struct Poster {
    source: CFRetained<CGEventSource>,
}

impl Poster {
    pub(super) fn new() -> Result<Self, PlatformError> {
        CGEventSource::new(CGEventSourceStateID::HIDSystemState)
            .map(|source| Self { source })
            .ok_or_else(|| {
                PlatformError::Failed("could not create an input event source".to_owned())
            })
    }

    fn post(&self, event: Option<CFRetained<CGEvent>>) -> Result<(), PlatformError> {
        let event = event
            .ok_or_else(|| PlatformError::Failed("could not create an input event".to_owned()))?;
        CGEvent::post(CGEventTapLocation::HIDEventTap, Some(&event));
        Ok(())
    }

    pub(super) fn mouse(
        &self,
        kind: CGEventType,
        at: Point,
        button: CGMouseButton,
        flags: CGEventFlags,
        click_state: i64,
    ) -> Result<(), PlatformError> {
        let event = CGEvent::new_mouse_event(Some(&self.source), kind, cg_point(at), button);
        if let Some(event) = &event {
            CGEvent::set_flags(Some(event), flags);
            if click_state > 0 {
                CGEvent::set_integer_value_field(
                    Some(event),
                    CGEventField::MouseEventClickState,
                    click_state,
                );
            }
        }
        self.post(event)
    }

    pub(super) fn key(
        &self,
        code: u16,
        is_down: bool,
        flags: CGEventFlags,
    ) -> Result<(), PlatformError> {
        let event = CGEvent::new_keyboard_event(Some(&self.source), code, is_down);
        if let Some(event) = &event {
            CGEvent::set_flags(Some(event), flags);
        }
        self.post(event)
    }

    /// A modifier changing state, posted the way hardware reports it: as FlagsChanged with
    /// the flags that hold afterwards.
    fn modifier(&self, code: u16, flags: CGEventFlags) -> Result<(), PlatformError> {
        let event = CGEvent::new_keyboard_event(Some(&self.source), code, true);
        if let Some(event) = &event {
            CGEvent::set_type(Some(event), CGEventType::FlagsChanged);
            CGEvent::set_flags(Some(event), flags);
        }
        self.post(event)
    }

    /// Types `units` (at most [`MAX_TEXT_UNITS`]) as one key press, independent of the layout.
    pub(super) fn text(&self, units: &[u16]) -> Result<(), PlatformError> {
        let units = &units[..units.len().min(MAX_TEXT_UNITS)];
        for is_down in [true, false] {
            // Key code 0 is a placeholder; the attached string is what apps insert.
            let event = CGEvent::new_keyboard_event(Some(&self.source), 0, is_down);
            if let Some(event) = &event {
                CGEvent::set_flags(Some(event), CGEventFlags::empty());
                // SAFETY: `units` is valid for `units.len()` UTF-16 code units for the call.
                unsafe {
                    CGEvent::keyboard_set_unicode_string(
                        Some(event),
                        units.len() as _,
                        units.as_ptr(),
                    );
                }
            }
            self.post(event)?;
        }
        Ok(())
    }

    /// Scrolls by whole lines; positive values scroll content up and left, as a wheel does.
    pub(super) fn scroll(
        &self,
        at: Point,
        vertical: i32,
        horizontal: i32,
    ) -> Result<(), PlatformError> {
        let event = CGEvent::new_scroll_wheel_event2(
            Some(&self.source),
            CGScrollEventUnit::Line,
            2,
            vertical,
            horizontal,
            0,
        );
        if let Some(event) = &event {
            CGEvent::set_location(Some(event), cg_point(at));
        }
        self.post(event)
    }
}

/// Where the pointer is now, in the global space.
pub(super) fn pointer_location() -> Result<Point, PlatformError> {
    let event = CGEvent::new(None)
        .ok_or_else(|| PlatformError::Failed("could not read the pointer position".to_owned()))?;
    let location = CGEvent::location(Some(&event));
    Ok(Point {
        x: location.x,
        y: location.y,
    })
}

pub(super) fn modifier_flags(modifiers: Modifiers) -> CGEventFlags {
    let mut flags = CGEventFlags::empty();
    flags.set(CGEventFlags::MaskShift, modifiers.shift);
    flags.set(CGEventFlags::MaskControl, modifiers.control);
    flags.set(CGEventFlags::MaskAlternate, modifiers.alt);
    flags.set(CGEventFlags::MaskCommand, modifiers.meta);
    flags
}

pub(super) fn key_flags(kind: KeyKind) -> CGEventFlags {
    match kind {
        KeyKind::Plain => CGEventFlags::empty(),
        KeyKind::Function => CGEventFlags::MaskSecondaryFn,
        KeyKind::Arrow => CGEventFlags::MaskSecondaryFn | CGEventFlags::MaskNumericPad,
    }
}

fn cg_point(point: Point) -> CGPoint {
    CGPoint::new(point.x, point.y)
}

/// Modifier keys held down for the length of an action. Apps that read the live keyboard
/// state (rather than the event's flags) see them too. Released on drop if not before, so
/// an error halfway never leaves a key stuck.
pub(super) struct HeldModifiers<'a> {
    poster: &'a Poster,
    /// Codes pressed so far with the flags in effect after each press.
    pressed: Vec<(u16, CGEventFlags)>,
}

impl<'a> HeldModifiers<'a> {
    pub(super) fn press(poster: &'a Poster, modifiers: Modifiers) -> Result<Self, PlatformError> {
        let mut held = Self {
            poster,
            pressed: Vec::new(),
        };
        let mut flags = CGEventFlags::empty();
        let keys = [
            (
                modifiers.control,
                keycodes::CONTROL,
                CGEventFlags::MaskControl,
            ),
            (modifiers.alt, keycodes::OPTION, CGEventFlags::MaskAlternate),
            (modifiers.shift, keycodes::SHIFT, CGEventFlags::MaskShift),
            (modifiers.meta, keycodes::COMMAND, CGEventFlags::MaskCommand),
        ];
        for (is_wanted, code, flag) in keys {
            if !is_wanted {
                continue;
            }
            flags |= flag;
            poster.modifier(code, flags)?;
            held.pressed.push((code, flags));
        }
        Ok(held)
    }

    pub(super) fn release(mut self) -> Result<(), PlatformError> {
        self.release_all()
    }

    fn release_all(&mut self) -> Result<(), PlatformError> {
        while let Some((code, _)) = self.pressed.pop() {
            let remaining = self
                .pressed
                .last()
                .map_or(CGEventFlags::empty(), |(_, flags)| *flags);
            self.poster.modifier(code, remaining)?;
        }
        Ok(())
    }
}

impl Drop for HeldModifiers<'_> {
    fn drop(&mut self) {
        if let Err(error) = self.release_all() {
            tracing::warn!(%error, "could not release modifier keys");
        }
    }
}

/// Gives the window server and the target app time to see one event before the next.
pub(super) fn pause(milliseconds: u64) {
    thread::sleep(Duration::from_millis(milliseconds));
}
