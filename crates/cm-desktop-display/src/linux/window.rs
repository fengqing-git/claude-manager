//! Toplevels and popups: what this computer shows as windows.

use std::collections::HashMap;

use cm_desktop_wire::{MAX_FRAME_RECTS, WindowId};
use wayland_protocols::xdg::decoration::zv1::server::zxdg_toplevel_decoration_v1::ZxdgToplevelDecorationV1;
use wayland_protocols::xdg::shell::server::xdg_popup::XdgPopup;
use wayland_protocols::xdg::shell::server::xdg_surface::XdgSurface;
use wayland_protocols::xdg::shell::server::xdg_toplevel::XdgToplevel;
use wayland_server::backend::ObjectId;
use wayland_server::protocol::wl_callback::WlCallback;

use crate::damage::Damage;
use crate::geometry::Rect;
use crate::positioner::Placement;
use crate::toplevel_states::ToplevelStates;

/// Stable for the life of an `xdg_toplevel` or `xdg_popup`; the wire id changes when a window
/// is unmapped and mapped again.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub(crate) struct WindowKey(pub u64);

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub(crate) struct Limits {
    pub min: (i32, i32),
    pub max: (i32, i32),
}

pub(crate) struct Toplevel {
    pub resource: XdgToplevel,
    pub title: Option<String>,
    pub pending_limits: Limits,
    pub limits: Limits,
    pub sent_limits: Option<Limits>,
    pub states: ToplevelStates,
    /// The size this computer asked for last, logical pixels; 0 lets the client choose.
    pub size: (i32, i32),
    pub decoration: Option<ZxdgToplevelDecorationV1>,
}

pub(crate) struct Popup {
    pub resource: XdgPopup,
    pub parent: WindowKey,
    pub placement: Placement,
    /// Window geometry relative to the parent's, as configured.
    pub position: Rect,
    pub has_grab: bool,
}

pub(crate) enum Kind {
    Toplevel(Toplevel),
    Popup(Popup),
}

/// What the last `window` message said.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Announced {
    pub parent: Option<WindowId>,
    pub rect: Rect,
}

pub(crate) struct Window {
    pub surface: ObjectId,
    pub xdg_surface: XdgSurface,
    pub kind: Kind,
    pub wire: Option<WindowId>,
    pub is_configure_sent: bool,
    pub last_configure: u32,
    pub is_acked: bool,
    /// The last configure the client acknowledged; its next commit applies it.
    pub acked_serial: u32,
    pub pending_geometry: Option<Rect>,
    pub geometry: Option<Rect>,
    pub announced: Option<Announced>,
    /// Window buffer pixels waiting for the next frame.
    pub damage: Damage,
    /// Frames sent and not answered yet, at most `State::frames_in_flight`.
    pub in_flight: crate::in_flight::InFlight,
    pub frame_serial: u64,
    /// Scale (120ths), width and height of the last frame sent.
    pub frame_size: Option<(u32, u32, u32)>,
    /// Most pixel bytes in one frame, once a frame of this size was too large to send.
    pub frame_cap: Option<usize>,
    /// Frame callbacks of the commits since the app last could draw: they go out with the next
    /// answer to one of this window's frames, or when drawing ahead, as a frame goes out with a
    /// place free behind it (`stream.rs`).
    pub callbacks: Vec<WlCallback>,
    pub times: crate::timing::FrameTimes,
}

impl Window {
    pub fn new(surface: ObjectId, xdg_surface: XdgSurface, kind: Kind) -> Self {
        Self {
            surface,
            xdg_surface,
            kind,
            wire: None,
            is_configure_sent: false,
            last_configure: 0,
            is_acked: false,
            acked_serial: 0,
            pending_geometry: None,
            geometry: None,
            announced: None,
            damage: Damage::new(MAX_FRAME_RECTS),
            in_flight: crate::in_flight::InFlight::default(),
            frame_serial: 0,
            frame_size: None,
            frame_cap: None,
            callbacks: Vec::new(),
            times: crate::timing::FrameTimes::default(),
        }
    }

    pub fn toplevel(&self) -> Option<&Toplevel> {
        match &self.kind {
            Kind::Toplevel(toplevel) => Some(toplevel),
            Kind::Popup(_) => None,
        }
    }

    pub fn toplevel_mut(&mut self) -> Option<&mut Toplevel> {
        match &mut self.kind {
            Kind::Toplevel(toplevel) => Some(toplevel),
            Kind::Popup(_) => None,
        }
    }

    pub fn popup(&self) -> Option<&Popup> {
        match &self.kind {
            Kind::Popup(popup) => Some(popup),
            Kind::Toplevel(_) => None,
        }
    }

    pub fn popup_mut(&mut self) -> Option<&mut Popup> {
        match &mut self.kind {
            Kind::Popup(popup) => Some(popup),
            Kind::Toplevel(_) => None,
        }
    }
}

#[derive(Default)]
pub(crate) struct Windows {
    pub all: HashMap<WindowKey, Window>,
    pub by_wire: HashMap<WindowId, WindowKey>,
    next_key: u64,
    next_wire: WindowId,
}

impl Windows {
    /// A key for a window about to be created.
    pub fn insert_placeholder(&mut self) -> WindowKey {
        self.next_key += 1;
        WindowKey(self.next_key)
    }

    pub fn get(&self, key: WindowKey) -> Option<&Window> {
        self.all.get(&key)
    }

    pub fn get_mut(&mut self, key: WindowKey) -> Option<&mut Window> {
        self.all.get_mut(&key)
    }

    pub fn by_wire(&self, id: WindowId) -> Option<WindowKey> {
        self.by_wire.get(&id).copied()
    }

    pub fn announced_count(&self) -> usize {
        self.by_wire.len()
    }

    /// Whether this computer shows a toplevel.
    pub fn has_toplevel(&self) -> bool {
        self.all
            .values()
            .any(|window| window.wire.is_some() && window.toplevel().is_some())
    }

    pub fn assign_wire(&mut self, key: WindowKey) -> WindowId {
        self.next_wire = self.next_wire.wrapping_add(1).max(1);
        let id = self.next_wire;
        self.by_wire.insert(id, key);
        if let Some(window) = self.all.get_mut(&key) {
            window.wire = Some(id);
        }
        id
    }

    pub fn release_wire(&mut self, key: WindowKey) -> Option<WindowId> {
        let window = self.all.get_mut(&key)?;
        let id = window.wire.take()?;
        self.by_wire.remove(&id);
        window.announced = None;
        window.in_flight.clear();
        window.frame_size = None;
        window.frame_cap = None;
        window.damage.clear();
        Some(id)
    }

    /// The toplevel a window belongs to (itself for a toplevel).
    pub fn root(&self, key: WindowKey) -> WindowKey {
        let mut current = key;
        for _ in 0..64 {
            match self.all.get(&current).and_then(Window::popup) {
                Some(popup) => current = popup.parent,
                None => return current,
            }
        }
        current
    }

    /// A popup's window geometry relative to its toplevel's, logical pixels.
    pub fn offset_in_root(&self, key: WindowKey) -> (i32, i32) {
        let mut offset = (0, 0);
        let mut current = key;
        for _ in 0..64 {
            match self.all.get(&current).and_then(Window::popup) {
                Some(popup) => {
                    offset.0 += popup.position.x;
                    offset.1 += popup.position.y;
                    current = popup.parent;
                }
                None => break,
            }
        }
        offset
    }

    pub fn children(&self, key: WindowKey) -> Vec<WindowKey> {
        self.all
            .iter()
            .filter(|(_, window)| window.popup().is_some_and(|popup| popup.parent == key))
            .map(|(child, _)| *child)
            .collect()
    }
}
