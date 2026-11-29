//! Pointer and keyboard input from this computer, delivered to the surface it lands on.

use wayland_server::Resource;
use wayland_server::backend::ObjectId;
use wayland_server::protocol::wl_keyboard::KeyState;
use wayland_server::protocol::wl_pointer::{self, Axis, AxisSource, ButtonState};
use wayland_server::protocol::wl_surface::WlSurface;

use crate::keys::MAX_KEY_CODE;
use crate::linux::commit::MAX_SUBSURFACE_DEPTH;
use crate::linux::state::{State, now_ms};
use crate::linux::surface::Role;
use crate::linux::window::WindowKey;

/// `BTN_LEFT` up to `BTN_TASK`.
const BUTTONS: std::ops::RangeInclusive<u32> = 0x110..=0x117;
/// One wheel notch in Wayland's `axis_value120` units, and the logical pixels the app's
/// windows send for it.
const WHEEL_NOTCH: f64 = 120.0;
const PIXELS_PER_NOTCH: f64 = 100.0;
/// Chromium multiplies `wl_pointer.axis` values by 12 (120 per "10 per notch"), touchpads
/// included: dividing first makes a pixel of finger scrolling a pixel of page.
const CHROMIUM_AXIS_FACTOR: f64 = 12.0;
/// The largest scroll step passed on, logical pixels.
const MAX_SCROLL: f64 = 10_000.0;

impl State {
    /// The pointer leaves whatever surface it was over (a drag takes over).
    pub(crate) fn end_pointer_focus(&mut self) {
        let Some((surface, _)) = self.seat.pointer_focus.take() else {
            return;
        };
        let serial = self.next_serial();
        for pointer in self.seat.pointers_of(&surface.id()) {
            pointer.leave(serial, &surface);
            frame(pointer);
        }
        self.seat.buttons.clear();
        self.seat.cursor = None;
    }

    pub fn pointer_motion(&mut self, key: WindowKey, x: f64, y: f64) {
        if self.drag.is_over_window() {
            return;
        }
        let Some(target) = self.hit_test(key, x, y) else {
            return;
        };
        let (surface, local_x, local_y) = target;
        let time = now_ms();
        self.focus_pointer(&surface, key, local_x, local_y);
        for pointer in self.seat.pointers_of(&surface.id()) {
            pointer.motion(time, local_x, local_y);
            frame(pointer);
        }
    }

    pub fn pointer_leave(&mut self, key: WindowKey) {
        let Some((surface, window)) = self.seat.pointer_focus.clone() else {
            return;
        };
        if window != key || !self.seat.buttons.is_empty() {
            return;
        }
        let serial = self.next_serial();
        for pointer in self.seat.pointers_of(&surface.id()) {
            pointer.leave(serial, &surface);
            frame(pointer);
        }
        self.seat.pointer_focus = None;
        self.seat.cursor = None;
    }

    pub fn pointer_button(&mut self, key: WindowKey, button: u32, is_pressed: bool) {
        if !BUTTONS.contains(&button) || self.drag.is_over_window() {
            return;
        }
        if is_pressed && !self.seat.grabs.is_empty() {
            let grab_root = self.windows.root(self.seat.grabs[0]);
            let is_same_client = self
                .window_surface_id(key)
                .zip(self.window_surface_id(grab_root))
                .is_some_and(|(this, grab)| this.same_client_as(&grab));
            if !is_same_client {
                self.dismiss_grabs();
            }
        }
        let focus = self
            .seat
            .pointer_focus
            .clone()
            .filter(|(_, window)| *window == key || !self.seat.buttons.is_empty());
        let Some((surface, _)) = focus else {
            return;
        };
        if is_pressed && !self.seat.buttons.insert(button) {
            return;
        }
        if !is_pressed && !self.seat.buttons.remove(&button) {
            return;
        }
        let serial = self.next_serial();
        if is_pressed {
            self.seat.note_press(serial);
        }
        let time = now_ms();
        let state = if is_pressed {
            ButtonState::Pressed
        } else {
            ButtonState::Released
        };
        for pointer in self.seat.pointers_of(&surface.id()) {
            pointer.button(serial, time, button, state);
            frame(pointer);
        }
    }

    pub fn scroll(&mut self, key: WindowKey, dx: f64, dy: f64, is_discrete: bool) {
        let Some((surface, window)) = self.seat.pointer_focus.clone() else {
            return;
        };
        if window != key {
            return;
        }
        let time = now_ms();
        let axes = [
            (Axis::HorizontalScroll, dx.clamp(-MAX_SCROLL, MAX_SCROLL)),
            (Axis::VerticalScroll, dy.clamp(-MAX_SCROLL, MAX_SCROLL)),
        ];
        for pointer in self.seat.pointers_of(&surface.id()) {
            let version = pointer.version();
            if version >= 5 {
                pointer.axis_source(if is_discrete {
                    AxisSource::Wheel
                } else {
                    AxisSource::Finger
                });
            }
            for (axis, value) in axes {
                if value == 0.0 {
                    continue;
                }
                if is_discrete {
                    let notches = value / PIXELS_PER_NOTCH;
                    if version >= 8 {
                        pointer.axis_value120(axis, (notches * WHEEL_NOTCH).round() as i32);
                    } else if version >= 5 {
                        pointer.axis_discrete(axis, notches.round() as i32);
                    }
                    pointer.axis(time, axis, notches * 10.0);
                } else {
                    pointer.axis(time, axis, value / CHROMIUM_AXIS_FACTOR);
                }
            }
            frame(pointer);
        }
    }

    pub fn key(&mut self, code: u32, is_pressed: bool) {
        if code == 0 || code > MAX_KEY_CODE {
            return;
        }
        let change = self.seat.keys.key(code, is_pressed);
        if !change.is_new {
            return;
        }
        let Some(surface) = self.seat.keyboard_focus.clone() else {
            return;
        };
        let serial = self.next_serial();
        if is_pressed {
            self.seat.note_key(serial);
        }
        let time = now_ms();
        let state = if is_pressed {
            KeyState::Pressed
        } else {
            KeyState::Released
        };
        let modifiers = self.seat.keys.modifiers();
        for keyboard in self.seat.keyboards_of(&surface.id()) {
            keyboard.key(serial, time, code, state);
            if change.modifiers_changed {
                keyboard.modifiers(
                    serial,
                    modifiers.depressed,
                    modifiers.latched,
                    modifiers.locked,
                    modifiers.group,
                );
            }
        }
    }

    pub fn keyboard_focus(&mut self, key: Option<WindowKey>) {
        let root = key.map(|key| self.windows.root(key));
        if root.is_none()
            || self
                .seat
                .grabs
                .first()
                .is_some_and(|grab| Some(self.windows.root(*grab)) != root)
        {
            self.dismiss_grabs();
        }
        self.seat.keyboard_window = root;
        self.refresh_keyboard_focus();
    }

    fn window_surface_id(&self, key: WindowKey) -> Option<ObjectId> {
        Some(self.windows.get(key)?.surface.clone())
    }

    fn focus_pointer(&mut self, surface: &WlSurface, key: WindowKey, x: f64, y: f64) {
        let current = self.seat.pointer_focus.clone();
        if current
            .as_ref()
            .is_some_and(|(focused, _)| focused.id() == surface.id())
        {
            return;
        }
        if let Some((old, _)) = &current {
            let serial = self.next_serial();
            for pointer in self.seat.pointers_of(&old.id()) {
                pointer.leave(serial, old);
                frame(pointer);
            }
        }
        let serial = self.next_serial();
        for pointer in self.seat.pointers_of(&surface.id()) {
            pointer.enter(serial, surface, x, y);
        }
        self.seat.pointer_focus = Some((surface.clone(), key));
        self.seat.cursor = None;
    }

    /// The surface under a point of a window (logical pixels from its top-left corner), and
    /// the point in that surface's coordinates.
    pub(crate) fn hit_test(&self, key: WindowKey, x: f64, y: f64) -> Option<(WlSurface, f64, f64)> {
        let geometry = self.geometry(key)?;
        let root = self.windows.get(key)?.surface.clone();
        let (x, y) = (x + f64::from(geometry.x), y + f64::from(geometry.y));
        if !self.seat.buttons.is_empty()
            && let Some((focused, window)) = &self.seat.pointer_focus
            && *window == key
        {
            let (dx, dy) = self.subsurface_offset(&focused.id());
            return Some((focused.clone(), x - f64::from(dx), y - f64::from(dy)));
        }
        self.surface_at(&root, x, y, 0).or_else(|| {
            let surface = self.surfaces.get(&root)?.resource.clone();
            Some((surface, x, y))
        })
    }

    fn surface_at(
        &self,
        id: &ObjectId,
        x: f64,
        y: f64,
        depth: usize,
    ) -> Option<(WlSurface, f64, f64)> {
        if depth > MAX_SUBSURFACE_DEPTH {
            return None;
        }
        let surface = self.surfaces.get(id)?;
        let child = |child: &ObjectId| {
            let Role::Subsurface(subsurface) = &self.surfaces.get(child)?.role else {
                return None;
            };
            self.surface_at(
                child,
                x - f64::from(subsurface.x),
                y - f64::from(subsurface.y),
                depth + 1,
            )
        };
        if let Some(hit) = surface.above.iter().rev().find_map(child) {
            return Some(hit);
        }
        if surface.has_content && surface.accepts_input_at(x, y) {
            return Some((surface.resource.clone(), x, y));
        }
        surface.below.iter().rev().find_map(child)
    }

    fn subsurface_offset(&self, id: &ObjectId) -> (i32, i32) {
        self.subsurface_root(id).map_or((0, 0), |(_, x, y)| (x, y))
    }
}

fn frame(pointer: &wl_pointer::WlPointer) {
    if pointer.version() >= 5 {
        pointer.frame();
    }
}
