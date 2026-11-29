//! `wl_subcompositor`: surfaces drawn into their parent, composited here on the CPU. Their
//! state applies on their own commit, as if they were all desynchronised.

use wayland_server::backend::{ClientId, ObjectId};
use wayland_server::protocol::wl_subcompositor::{self, WlSubcompositor};
use wayland_server::protocol::wl_subsurface::{self, WlSubsurface};
use wayland_server::{Client, DataInit, Dispatch, DisplayHandle, GlobalDispatch, New, Resource};

use crate::linux::state::State;
use crate::linux::surface::{Role, Subsurface};
use crate::roles::{RoleKind, may_take};

impl GlobalDispatch<WlSubcompositor, ()> for State {
    fn bind(
        _: &mut Self,
        _: &DisplayHandle,
        _: &Client,
        resource: New<WlSubcompositor>,
        _: &(),
        data_init: &mut DataInit<'_, Self>,
    ) {
        data_init.init(resource, ());
    }
}

impl Dispatch<WlSubcompositor, ()> for State {
    fn request(
        state: &mut Self,
        _: &Client,
        resource: &WlSubcompositor,
        request: wl_subcompositor::Request,
        _: &(),
        _: &DisplayHandle,
        data_init: &mut DataInit<'_, Self>,
    ) {
        if let wl_subcompositor::Request::GetSubsurface {
            id,
            surface,
            parent,
        } = request
        {
            let (child, parent) = (surface.id(), parent.id());
            let is_free = state
                .surfaces
                .get(&child)
                .is_some_and(|surface| may_take(surface.role_kind(), RoleKind::Subsurface));
            if !is_free || child == parent || !state.surfaces.contains_key(&parent) {
                resource.post_error(wl_subcompositor::Error::BadSurface, "bad subsurface");
                return;
            }
            data_init.init(id, child.clone());
            if let Some(entry) = state.surfaces.get_mut(&child) {
                entry.role = Role::Subsurface(Subsurface {
                    parent: parent.clone(),
                    x: 0,
                    y: 0,
                });
            }
            if let Some(entry) = state.surfaces.get_mut(&parent) {
                entry.above.push(child);
            }
        }
    }
}

impl Dispatch<WlSubsurface, ObjectId> for State {
    fn request(
        state: &mut Self,
        _: &Client,
        _: &WlSubsurface,
        request: wl_subsurface::Request,
        child: &ObjectId,
        _: &DisplayHandle,
        _: &mut DataInit<'_, Self>,
    ) {
        match request {
            wl_subsurface::Request::SetPosition { x, y } => {
                let window = state.window_of_surface(child);
                if let Some(Role::Subsurface(subsurface)) = state
                    .surfaces
                    .get_mut(child)
                    .map(|surface| &mut surface.role)
                    && (subsurface.x, subsurface.y) != (x, y)
                {
                    subsurface.x = x;
                    subsurface.y = y;
                    if let Some(key) = window {
                        state.damage_whole_window(key);
                    }
                }
            }
            wl_subsurface::Request::PlaceAbove { sibling } => {
                state.restack(child, &sibling.id(), true)
            }
            wl_subsurface::Request::PlaceBelow { sibling } => {
                state.restack(child, &sibling.id(), false)
            }
            _ => {}
        }
    }

    fn destroyed(state: &mut Self, _: ClientId, _: &WlSubsurface, child: &ObjectId) {
        let window = state.window_of_surface(child);
        let Some(surface) = state.surfaces.get_mut(child) else {
            return;
        };
        let Role::Subsurface(subsurface) = std::mem::replace(&mut surface.role, Role::None) else {
            return;
        };
        if let Some(parent) = state.surfaces.get_mut(&subsurface.parent) {
            parent.below.retain(|other| other != child);
            parent.above.retain(|other| other != child);
        }
        if let Some(key) = window {
            state.damage_whole_window(key);
            state.try_send_frame(key);
        }
    }
}

impl State {
    /// Puts a subsurface just above or below a sibling, or right above or below its parent.
    fn restack(&mut self, child: &ObjectId, sibling: &ObjectId, is_above: bool) {
        let Some(Role::Subsurface(subsurface)) =
            self.surfaces.get(child).map(|surface| &surface.role)
        else {
            return;
        };
        let parent_id = subsurface.parent.clone();
        let window = self.window_of_surface(child);
        let Some(parent) = self.surfaces.get_mut(&parent_id) else {
            return;
        };
        parent.below.retain(|other| other != child);
        parent.above.retain(|other| other != child);
        if *sibling == parent_id {
            if is_above {
                parent.above.insert(0, child.clone());
            } else {
                parent.below.push(child.clone());
            }
        } else if let Some(index) = parent.above.iter().position(|other| other == sibling) {
            parent
                .above
                .insert(if is_above { index + 1 } else { index }, child.clone());
        } else if let Some(index) = parent.below.iter().position(|other| other == sibling) {
            parent
                .below
                .insert(if is_above { index + 1 } else { index }, child.clone());
        } else {
            parent.above.push(child.clone());
        }
        if let Some(key) = window {
            self.damage_whole_window(key);
        }
    }
}
