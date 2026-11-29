//! What a surface's commit means for the window it belongs to.

use wayland_protocols::xdg::shell::server::xdg_surface;
use wayland_server::Resource;
use wayland_server::backend::ObjectId;

use crate::geometry::Rect;
use crate::linux::state::State;
use crate::linux::surface::Role;
use crate::linux::window::WindowKey;

enum Target {
    Nothing,
    Window(WindowKey),
    Subsurface,
}

/// Deepest subsurface tree followed.
pub(crate) const MAX_SUBSURFACE_DEPTH: usize = 16;

impl State {
    pub fn commit_surface(&mut self, id: &ObjectId) {
        let Some(surface) = self.surfaces.get_mut(id) else {
            return;
        };
        if let Role::Xdg {
            xdg_surface,
            window,
        } = &surface.role
        {
            let is_configured = window
                .and_then(|key| self.windows.get(key))
                .is_some_and(|window| window.is_acked);
            if matches!(surface.pending.buffer, Some(Some(_))) && !is_configured {
                xdg_surface.post_error(
                    xdg_surface::Error::UnconfiguredBuffer,
                    "a buffer before the first configure was acknowledged",
                );
                return;
            }
        }
        let target = match &surface.role {
            Role::Xdg {
                window: Some(key), ..
            } => Target::Window(*key),
            Role::Subsurface(_) => Target::Subsurface,
            _ => Target::Nothing,
        };
        let committed = surface.commit();
        match target {
            Target::Nothing => self.defer_callbacks(committed.callbacks),
            Target::Window(key) => self.commit_window(key, committed),
            Target::Subsurface => {
                let Some((root, x, y)) = self.subsurface_root(id) else {
                    self.defer_callbacks(committed.callbacks);
                    return;
                };
                let window = self.surfaces.get(&root).and_then(|root| root.window());
                let Some(key) = window else {
                    self.defer_callbacks(committed.callbacks);
                    return;
                };
                if committed.is_resized || committed.is_unmapped {
                    self.damage_whole_window(key);
                } else {
                    let scale = self.surfaces.get(id).map_or(1, |surface| surface.scale);
                    let rects: Vec<Rect> = committed
                        .damage
                        .iter()
                        .map(|rect| rect.translate(x * scale, y * scale))
                        .collect();
                    self.damage_window(key, &rects);
                }
                if let Some(window) = self.windows.get_mut(key) {
                    window.callbacks.extend(committed.callbacks);
                }
                self.try_send_frame(key);
                self.settle_callbacks(key);
            }
        }
    }

    /// The xdg surface a subsurface is drawn in, and its position there in logical pixels.
    pub fn subsurface_root(&self, id: &ObjectId) -> Option<(ObjectId, i32, i32)> {
        let mut current = id.clone();
        let (mut x, mut y) = (0, 0);
        for _ in 0..MAX_SUBSURFACE_DEPTH {
            match &self.surfaces.get(&current)?.role {
                Role::Subsurface(subsurface) => {
                    x += subsurface.x;
                    y += subsurface.y;
                    current = subsurface.parent.clone();
                }
                Role::Xdg { .. } => return Some((current, x, y)),
                _ => return None,
            }
        }
        None
    }

    /// The window a surface (or a subsurface of it) is part of.
    pub fn window_of_surface(&self, id: &ObjectId) -> Option<WindowKey> {
        let root = self
            .subsurface_root(id)
            .map_or(id.clone(), |(root, _, _)| root);
        self.surfaces.get(&root)?.window()
    }

    pub fn destroy_surface(&mut self, id: &ObjectId) {
        let window = self.window_of_surface(id);
        let Some(surface) = self.surfaces.remove(id) else {
            return;
        };
        for child in surface.below.iter().chain(&surface.above) {
            if let Some(child) = self.surfaces.get_mut(child) {
                child.role = Role::None;
            }
        }
        if let Role::Subsurface(subsurface) = &surface.role
            && let Some(parent) = self.surfaces.get_mut(&subsurface.parent)
        {
            parent.below.retain(|child| child != id);
            parent.above.retain(|child| child != id);
        }
        self.defer_callbacks(surface.pending.callbacks);
        self.seat.forget_surface(id);
        self.text_inputs.forget_surface(id);
        if let Some(key) = window {
            if matches!(surface.role, Role::Subsurface(_)) {
                self.damage_whole_window(key);
                self.try_send_frame(key);
            } else {
                self.close_window(key);
            }
        }
    }
}
