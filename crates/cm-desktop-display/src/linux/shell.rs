//! `xdg_wm_base`, `xdg_positioner` and `xdg_surface`.

use std::sync::Mutex;

use wayland_protocols::xdg::shell::server::xdg_positioner::{self, XdgPositioner};
use wayland_protocols::xdg::shell::server::xdg_surface::{self, XdgSurface};
use wayland_protocols::xdg::shell::server::xdg_wm_base::{self, XdgWmBase};
use wayland_server::backend::ObjectId;
use wayland_server::{
    Client, DataInit, Dispatch, DisplayHandle, GlobalDispatch, New, Resource, WEnum,
};

use crate::geometry::Rect;
use crate::linux::state::State;
use crate::linux::surface::Role;
use crate::linux::window::{Kind, Limits, Popup, Toplevel, Window};
use crate::positioner::{Placement, sides};
use crate::roles::{RoleKind, may_take};
use crate::toplevel_states::ToplevelStates;

impl GlobalDispatch<XdgWmBase, ()> for State {
    fn bind(
        _: &mut Self,
        _: &DisplayHandle,
        _: &Client,
        resource: New<XdgWmBase>,
        _: &(),
        data_init: &mut DataInit<'_, Self>,
    ) {
        data_init.init(resource, ());
    }
}

impl Dispatch<XdgWmBase, ()> for State {
    fn request(
        state: &mut Self,
        _: &Client,
        resource: &XdgWmBase,
        request: xdg_wm_base::Request,
        _: &(),
        _: &DisplayHandle,
        data_init: &mut DataInit<'_, Self>,
    ) {
        match request {
            xdg_wm_base::Request::CreatePositioner { id } => {
                data_init.init(id, Mutex::new(Placement::default()));
            }
            xdg_wm_base::Request::GetXdgSurface { id, surface } => {
                let surface_id = surface.id();
                let Some(entry) = state.surfaces.get_mut(&surface_id) else {
                    return;
                };
                if !may_take(entry.role_kind(), RoleKind::Xdg) {
                    resource.post_error(xdg_wm_base::Error::Role, "the surface has a role");
                    return;
                }
                entry.forget_content();
                let xdg_surface = data_init.init(id, surface_id);
                entry.role = Role::Xdg {
                    xdg_surface,
                    window: None,
                };
            }
            _ => {}
        }
    }
}

impl Dispatch<XdgPositioner, Mutex<Placement>> for State {
    fn request(
        _: &mut Self,
        _: &Client,
        resource: &XdgPositioner,
        request: xdg_positioner::Request,
        placement: &Mutex<Placement>,
        _: &DisplayHandle,
        _: &mut DataInit<'_, Self>,
    ) {
        let Ok(mut placement) = placement.lock() else {
            return;
        };
        match request {
            xdg_positioner::Request::SetSize { width, height } => {
                if width < 1 || height < 1 {
                    resource.post_error(xdg_positioner::Error::InvalidInput, "size below 1");
                    return;
                }
                placement.width = width;
                placement.height = height;
            }
            xdg_positioner::Request::SetAnchorRect {
                x,
                y,
                width,
                height,
            } => {
                if width < 0 || height < 0 {
                    resource.post_error(xdg_positioner::Error::InvalidInput, "negative size");
                    return;
                }
                placement.anchor_rect = Rect::new(x, y, width, height);
            }
            xdg_positioner::Request::SetAnchor { anchor } => {
                placement.anchor = sides(anchor.into_result().map_or(0, |anchor| anchor as u32));
            }
            xdg_positioner::Request::SetGravity { gravity } => {
                placement.gravity =
                    sides(gravity.into_result().map_or(0, |gravity| gravity as u32));
            }
            xdg_positioner::Request::SetConstraintAdjustment {
                constraint_adjustment,
            } => {
                placement.adjustment = match constraint_adjustment {
                    WEnum::Value(adjustment) => adjustment.bits(),
                    WEnum::Unknown(raw) => raw,
                };
            }
            xdg_positioner::Request::SetOffset { x, y } => placement.offset = (x, y),
            _ => {}
        }
    }
}

impl Dispatch<XdgSurface, ObjectId> for State {
    fn request(
        state: &mut Self,
        _: &Client,
        resource: &XdgSurface,
        request: xdg_surface::Request,
        surface_id: &ObjectId,
        _: &DisplayHandle,
        data_init: &mut DataInit<'_, Self>,
    ) {
        match request {
            xdg_surface::Request::GetToplevel { id } => {
                if state.has_window(surface_id) {
                    resource.post_error(xdg_surface::Error::AlreadyConstructed, "has a role");
                    return;
                }
                let key = state.windows.insert_placeholder();
                let toplevel = data_init.init(id, key);
                let window = Window::new(
                    surface_id.clone(),
                    resource.clone(),
                    Kind::Toplevel(Toplevel {
                        resource: toplevel,
                        title: None,
                        pending_limits: Limits::default(),
                        limits: Limits::default(),
                        sent_limits: None,
                        states: ToplevelStates::default(),
                        size: (0, 0),
                        decoration: None,
                    }),
                );
                state.attach_window(surface_id, key, window);
                if let Some(client) = resource.client() {
                    state.note_toplevel(key, &client);
                }
            }
            xdg_surface::Request::GetPopup {
                id,
                parent,
                positioner,
            } => {
                if state.has_window(surface_id) {
                    resource.post_error(xdg_surface::Error::AlreadyConstructed, "has a role");
                    return;
                }
                let parent = parent
                    .and_then(|parent| parent.data::<ObjectId>().cloned())
                    .and_then(|parent| state.surfaces.get(&parent)?.window());
                let placement = positioner
                    .data::<Mutex<Placement>>()
                    .and_then(|placement| placement.lock().ok().map(|placement| *placement));
                let key = state.windows.insert_placeholder();
                let popup = data_init.init(id, key);
                let (Some(parent), Some(placement)) = (parent, placement) else {
                    resource.post_error(
                        xdg_surface::Error::NotConstructed,
                        "popups need a mapped xdg parent",
                    );
                    return;
                };
                if placement.width < 1 {
                    resource.post_error(
                        xdg_surface::Error::InvalidSize,
                        "the positioner has no size",
                    );
                    return;
                }
                let window = Window::new(
                    surface_id.clone(),
                    resource.clone(),
                    Kind::Popup(Popup {
                        resource: popup,
                        parent,
                        placement,
                        position: Rect::new(0, 0, placement.width, placement.height),
                        has_grab: false,
                    }),
                );
                state.attach_window(surface_id, key, window);
            }
            xdg_surface::Request::SetWindowGeometry {
                x,
                y,
                width,
                height,
            } => {
                if width < 1 || height < 1 {
                    resource.post_error(xdg_surface::Error::InvalidSize, "geometry below 1");
                    return;
                }
                if let Some(window) = state
                    .surfaces
                    .get(surface_id)
                    .and_then(|surface| surface.window())
                    .and_then(|key| state.windows.get_mut(key))
                {
                    window.pending_geometry = Some(Rect::new(x, y, width, height));
                }
            }
            xdg_surface::Request::AckConfigure { serial } => {
                if let Some(window) = state
                    .surfaces
                    .get(surface_id)
                    .and_then(|surface| surface.window())
                    .and_then(|key| state.windows.get_mut(key))
                    && window.is_configure_sent
                    && serial.wrapping_sub(window.last_configure) as i32 <= 0
                {
                    window.is_acked = true;
                    window.acked_serial = serial;
                }
            }
            _ => {}
        }
    }

    /// The surface may take a role again; a toplevel or popup left behind goes with it.
    fn destroyed(
        state: &mut Self,
        _: wayland_server::backend::ClientId,
        resource: &XdgSurface,
        surface_id: &ObjectId,
    ) {
        let Some(surface) = state.surfaces.get_mut(surface_id) else {
            return;
        };
        let window = match &surface.role {
            Role::Xdg {
                xdg_surface,
                window,
            } if xdg_surface.id() == resource.id() => *window,
            _ => return,
        };
        surface.role = Role::None;
        if let Some(key) = window {
            state.close_window(key);
        }
    }
}

impl State {
    fn has_window(&self, surface_id: &ObjectId) -> bool {
        self.surfaces
            .get(surface_id)
            .is_some_and(|surface| surface.window().is_some())
    }

    fn attach_window(
        &mut self,
        surface_id: &ObjectId,
        key: crate::linux::window::WindowKey,
        window: Window,
    ) {
        self.windows.all.insert(key, window);
        if let Some(surface) = self.surfaces.get_mut(surface_id)
            && let Role::Xdg { window, .. } = &mut surface.role
        {
            *window = Some(key);
            surface.forget_content();
        }
    }
}
