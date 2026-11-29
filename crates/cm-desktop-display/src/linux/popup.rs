//! `xdg_popup`: menus, tooltips and dropdowns, and the grab that dismisses them.

use std::sync::Mutex;

use wayland_protocols::xdg::shell::server::xdg_popup::{self, XdgPopup};
use wayland_server::{Client, DataInit, Dispatch, DisplayHandle, Resource};

use crate::linux::state::State;
use crate::linux::window::WindowKey;
use crate::positioner::Placement;

impl Dispatch<XdgPopup, WindowKey> for State {
    fn request(
        state: &mut Self,
        _: &Client,
        resource: &XdgPopup,
        request: xdg_popup::Request,
        key: &WindowKey,
        _: &DisplayHandle,
        _: &mut DataInit<'_, Self>,
    ) {
        let key = *key;
        match request {
            xdg_popup::Request::Grab { serial, .. } => {
                if !state.seat.is_recent_input(serial) {
                    resource.popup_done();
                    return;
                }
                if let Some(popup) = state.windows.get_mut(key).and_then(|w| w.popup_mut()) {
                    popup.has_grab = true;
                }
                state.seat.grabs.push(key);
                state.refresh_keyboard_focus();
            }
            xdg_popup::Request::Reposition { positioner, token } => {
                let placement = positioner
                    .data::<Mutex<Placement>>()
                    .and_then(|placement| placement.lock().ok().map(|placement| *placement));
                let Some(placement) = placement else {
                    return;
                };
                let bounds = state.popup_bounds(key);
                let serial = state.next_serial();
                let Some(window) = state.windows.get_mut(key) else {
                    return;
                };
                let Some(popup) = window.popup_mut() else {
                    return;
                };
                popup.placement = placement;
                let Some(bounds) = bounds else {
                    return;
                };
                let placed = placement.place(&bounds);
                popup.position = placed;
                if resource.version() >= 3 {
                    resource.repositioned(token);
                }
                resource.configure(placed.x, placed.y, placed.width, placed.height);
                window.xdg_surface.configure(serial);
                window.last_configure = serial;
                state.announce_geometry(key);
            }
            _ => {}
        }
    }

    fn destroyed(
        state: &mut Self,
        _: wayland_server::backend::ClientId,
        _: &XdgPopup,
        key: &WindowKey,
    ) {
        state.seat.grabs.retain(|grab| *grab != *key);
        state.close_window(*key);
    }
}

impl State {
    /// Tells the client to close a popup and the ones above it.
    pub fn dismiss_popup(&mut self, key: WindowKey) {
        for child in self.windows.children(key) {
            self.dismiss_popup(child);
        }
        if let Some(popup) = self.windows.get(key).and_then(|window| window.popup()) {
            popup.resource.popup_done();
        }
        if let Some(id) = self.windows.release_wire(key) {
            self.host.send(&cm_desktop_wire::ToHost::Closed { id });
        }
        self.seat.grabs.retain(|grab| *grab != key);
    }

    /// Closes the whole grabbing chain, from the top.
    pub fn dismiss_grabs(&mut self) {
        let Some(bottom) = self.seat.grabs.first().copied() else {
            return;
        };
        self.dismiss_popup(bottom);
        self.seat.grabs.clear();
        self.refresh_keyboard_focus();
    }
}
