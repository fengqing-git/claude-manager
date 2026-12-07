//! Windows appearing, changing and going away, as this computer is told about them.

use cm_desktop_wire::{MAX_BUFFER_SIDE, MAX_TITLE_CHARS, MAX_WINDOWS, Role as WireRole, ToHost};
use wayland_protocols::xdg::shell::server::xdg_toplevel;
use wayland_server::Resource;
use wayland_server::backend::ObjectId;

use crate::geometry::Rect;
use crate::linux::state::{State, trace};
use crate::linux::surface::Committed;
use crate::linux::window::{Announced, Kind, Window, WindowKey};
use crate::scale::place;
use crate::toplevel_states::ToplevelStates;

impl State {
    pub fn commit_window(&mut self, key: WindowKey, committed: Committed) {
        let Some(window) = self.windows.get_mut(key) else {
            self.defer_callbacks(committed.callbacks);
            return;
        };
        window.callbacks.extend(committed.callbacks);
        if !window.is_configure_sent {
            self.send_initial_configure(key);
            self.settle_callbacks(key);
            return;
        }
        if let Some(geometry) = window.pending_geometry.take() {
            window.geometry = Some(geometry);
        }
        if let Kind::Toplevel(toplevel) = &mut window.kind {
            toplevel.limits = toplevel.pending_limits;
        }
        if committed.is_unmapped {
            self.unmap_window(key);
            return;
        }
        let is_mappable = window.is_acked
            && self
                .surfaces
                .get(&window.surface)
                .is_some_and(|surface| surface.has_content);
        if window.wire.is_none() && is_mappable {
            self.map_window(key);
        }
        if self
            .windows
            .get(key)
            .is_some_and(|window| window.wire.is_some())
        {
            if committed.is_rescaled_in_place
                && self
                    .windows
                    .get(key)
                    .is_some_and(|window| window.toplevel().is_some())
            {
                self.rescaled_in_place(key);
            }
            self.repaint_commit(key, &committed.damage, committed.is_resized);
            self.announce_geometry(key);
            if committed.is_resized {
                self.damage_whole_window(key);
            } else {
                let surface = self.windows.get(key).map(|window| window.surface.clone());
                if let Some(surface) = surface {
                    self.damage_window(key, &committed.damage, &surface, (0, 0));
                }
            }
            self.send_limits(key);
            self.try_send_frame(key);
        }
        self.settle_callbacks(key);
    }

    /// The window geometry in the root surface's logical pixels.
    pub fn geometry(&self, key: WindowKey) -> Option<Rect> {
        let window = self.windows.get(key)?;
        if let Some(geometry) = window.geometry
            && !geometry.is_empty()
        {
            return Some(geometry);
        }
        let (width, height) = self.surfaces.get(&window.surface)?.logical_size();
        Some(Rect::from_size(width, height))
    }

    /// Adds damage in the buffer pixels of `surface`, which is part of the window, `offset`
    /// logical pixels from its root surface's corner: where it lands in the window's frame.
    pub fn damage_window(
        &mut self,
        key: WindowKey,
        rects: &[Rect],
        surface: &ObjectId,
        offset: (i32, i32),
    ) {
        let Some(geometry) = self.geometry(key) else {
            return;
        };
        let Some(window) = self.windows.get_mut(key) else {
            return;
        };
        let (Some(root), Some(surface)) = (
            self.surfaces.get(&window.surface),
            self.surfaces.get(surface),
        ) else {
            return;
        };
        let offset = (
            offset.0.saturating_sub(geometry.x),
            offset.1.saturating_sub(geometry.y),
        );
        let (x, y) = place(offset, surface.mapping.origin(), root.drawn_scale);
        if !rects.is_empty() {
            window.times.damaged();
            window.in_flight.damaged(std::time::Instant::now());
        }
        for rect in rects {
            window.damage.add(rect.translate(x, y));
        }
    }

    pub fn damage_whole_window(&mut self, key: WindowKey) {
        if let Some(window) = self.windows.get_mut(key) {
            window.times.damaged();
            window.in_flight.damaged(std::time::Instant::now());
            window.frame_size = None;
            window.damage.add(Rect::new(0, 0, i32::MAX, i32::MAX));
        }
    }

    fn map_window(&mut self, key: WindowKey) {
        if self.windows.announced_count() >= MAX_WINDOWS {
            eprintln!("cm-desktop-display: too many windows; not showing another");
            return;
        }
        let root = self.windows.root(key);
        if root != key
            && self
                .windows
                .get(root)
                .is_none_or(|root| root.wire.is_none())
        {
            return;
        }
        let Some(geometry) = self.geometry(key) else {
            return;
        };
        if let Some(window) = self.windows.get(key)
            && let Some(toplevel) = window.toplevel()
        {
            let surface = self
                .surfaces
                .get(&window.surface)
                .map(|surface| surface.logical_size())
                .unwrap_or_default();
            trace(&format!(
                "a toplevel maps: geometry {},{} {}×{}, surface {}×{}, asked {}×{}",
                geometry.x,
                geometry.y,
                geometry.width,
                geometry.height,
                surface.0,
                surface.1,
                toplevel.size.0,
                toplevel.size.1
            ));
        }
        self.windows.assign_wire(key);
        self.enter_output(key);
        self.announce_geometry(key);
        let Some(window) = self.windows.get(key) else {
            return;
        };
        if let (Some(id), Some(title)) = (
            window.wire,
            window
                .toplevel()
                .and_then(|toplevel| toplevel.title.clone()),
        ) {
            self.send(&ToHost::Title { id, title });
        }
        self.damage_whole_window(key);
    }

    /// Sends `window` when the window's place or size changed since the last one; never the
    /// size of a hidden resize.
    pub fn announce_geometry(&mut self, key: WindowKey) {
        if self.repaints.is_hidden(key) {
            return;
        }
        let Some(geometry) = self.geometry(key) else {
            return;
        };
        let root = self.windows.root(key);
        let parent = if root == key {
            None
        } else {
            match self.windows.get(root).and_then(|root| root.wire) {
                Some(id) => Some(id),
                None => return,
            }
        };
        let (x, y) = self.windows.offset_in_root(key);
        let max = MAX_BUFFER_SIDE as i32;
        let rect = Rect::new(
            x,
            y,
            geometry.width.clamp(1, max),
            geometry.height.clamp(1, max),
        );
        let Some(window) = self.windows.get_mut(key) else {
            return;
        };
        let Some(id) = window.wire else {
            return;
        };
        let announced = Announced { parent, rect };
        if window.announced == Some(announced) {
            return;
        }
        window.announced = Some(announced);
        let role = match window.kind {
            Kind::Toplevel(_) => WireRole::Toplevel,
            Kind::Popup(_) => WireRole::Popup,
        };
        self.host.send(&ToHost::Window {
            id,
            role,
            parent,
            x: rect.x,
            y: rect.y,
            width: rect.width as u32,
            height: rect.height as u32,
        });
    }

    fn send_limits(&mut self, key: WindowKey) {
        let Some(window) = self.windows.get_mut(key) else {
            return;
        };
        let Some(id) = window.wire else {
            return;
        };
        let Some(toplevel) = window.toplevel_mut() else {
            return;
        };
        if toplevel.sent_limits == Some(toplevel.limits) {
            return;
        }
        toplevel.sent_limits = Some(toplevel.limits);
        let side = |value: i32| value.clamp(0, MAX_BUFFER_SIDE as i32) as u32;
        let limits = toplevel.limits;
        self.host.send(&ToHost::Limits {
            id,
            min_width: side(limits.min.0),
            min_height: side(limits.min.1),
            max_width: side(limits.max.0),
            max_height: side(limits.max.1),
        });
    }

    pub fn set_title(&mut self, key: WindowKey, title: String) {
        let title: String = title.chars().take(MAX_TITLE_CHARS).collect();
        let Some(window) = self.windows.get_mut(key) else {
            return;
        };
        let wire = window.wire;
        let Some(toplevel) = window.toplevel_mut() else {
            return;
        };
        if toplevel.title.as_deref() == Some(title.as_str()) {
            return;
        }
        toplevel.title = Some(title.clone());
        if let Some(id) = wire {
            self.host.send(&ToHost::Title { id, title });
        }
    }

    /// The client unmapped the window (a null buffer): it may map it again later.
    pub fn unmap_window(&mut self, key: WindowKey) {
        self.remember_size(key);
        self.repaints.forget(key);
        self.dismiss_children(key);
        if let Some(id) = self.windows.release_wire(key) {
            self.host.send(&ToHost::Closed { id });
        }
        if let Some(window) = self.windows.get_mut(key) {
            window.is_configure_sent = false;
            window.is_acked = false;
            window.geometry = None;
            if let Some(toplevel) = window.toplevel_mut() {
                toplevel.sent_limits = None;
            }
        }
        self.seat.forget_window(key);
        self.settle_callbacks(key);
    }

    /// The `xdg_toplevel` or `xdg_popup` is gone.
    pub fn close_window(&mut self, key: WindowKey) {
        self.remember_size(key);
        self.repaints.forget(key);
        self.forget_main_window(key);
        self.dismiss_children(key);
        if let Some(id) = self.windows.release_wire(key) {
            self.host.send(&ToHost::Closed { id });
        }
        self.seat.forget_window(key);
        if let Some(window) = self.windows.all.remove(&key) {
            self.defer_callbacks(window.callbacks);
            if let Some(surface) = self.surfaces.get_mut(&window.surface)
                && let crate::linux::surface::Role::Xdg { window, .. } = &mut surface.role
            {
                *window = None;
            }
        }
        self.refresh_keyboard_focus();
    }

    fn dismiss_children(&mut self, key: WindowKey) {
        for child in self.windows.children(key) {
            self.dismiss_popup(child);
        }
    }

    /// This computer's size and state for a toplevel.
    pub fn configure_toplevel(&mut self, key: WindowKey, size: (i32, i32), states: ToplevelStates) {
        let max = MAX_BUFFER_SIDE as i32 / self.output.whole_scale().max(1);
        let serial = self.next_serial();
        let Some(window) = self.windows.get_mut(key) else {
            return;
        };
        let Kind::Toplevel(toplevel) = &mut window.kind else {
            return;
        };
        toplevel.size = (size.0.clamp(0, max), size.1.clamp(0, max));
        toplevel.states = states;
        if !window.is_configure_sent {
            return;
        }
        let states = states.to_bytes(toplevel.resource.version());
        toplevel
            .resource
            .configure(toplevel.size.0, toplevel.size.1, states);
        window.xdg_surface.configure(serial);
        window.last_configure = serial;
        self.repaint_configured(key, serial);
        self.resend_whole(key);
    }

    /// The next frame of a toplevel and of each of its popups is whole: this computer may
    /// have lost what it had (a reloaded page).
    fn resend_whole(&mut self, key: WindowKey) {
        let mut pending = vec![key];
        while let Some(current) = pending.pop() {
            pending.extend(self.windows.children(current));
            self.damage_whole_window(current);
            self.try_send_frame(current);
        }
    }

    fn send_initial_configure(&mut self, key: WindowKey) {
        let remembered = self.remembered_size(key);
        let (bounds_width, bounds_height) = (self.output.width as i32, self.output.height as i32);
        let placement = self.popup_bounds(key);
        let serial = self.next_serial();
        let Some(window) = self.windows.get_mut(key) else {
            return;
        };
        match &mut window.kind {
            Kind::Toplevel(toplevel) => {
                if toplevel.size == (0, 0)
                    && let Some(size) = remembered
                {
                    toplevel.size = size;
                }
                let resource = &toplevel.resource;
                if resource.version() >= 4 {
                    resource.configure_bounds(bounds_width, bounds_height);
                }
                if resource.version() >= 5 {
                    let capabilities = [
                        xdg_toplevel::WmCapabilities::Maximize,
                        xdg_toplevel::WmCapabilities::Fullscreen,
                        xdg_toplevel::WmCapabilities::Minimize,
                    ];
                    let bytes = capabilities
                        .iter()
                        .flat_map(|capability| (*capability as u32).to_ne_bytes())
                        .collect();
                    resource.wm_capabilities(bytes);
                }
                if let Some(decoration) = &toplevel.decoration {
                    decoration.configure(
                        wayland_protocols::xdg::decoration::zv1::server::zxdg_toplevel_decoration_v1::Mode::ServerSide,
                    );
                }
                resource.configure(
                    toplevel.size.0,
                    toplevel.size.1,
                    toplevel.states.to_bytes(resource.version()),
                );
            }
            Kind::Popup(popup) => {
                let Some(bounds) = placement else {
                    return;
                };
                let placed = popup.placement.place(&bounds);
                popup.position = placed;
                popup
                    .resource
                    .configure(placed.x, placed.y, placed.width, placed.height);
            }
        }
        window.xdg_surface.configure(serial);
        window.last_configure = serial;
        window.is_configure_sent = true;
        self.enter_output(key);
    }

    /// The toplevel's bounds as seen from a popup's parent.
    pub fn popup_bounds(&self, key: WindowKey) -> Option<Rect> {
        let parent = self.windows.get(key)?.popup()?.parent;
        let root = self.windows.root(parent);
        let (x, y) = self.windows.offset_in_root(parent);
        let size = self
            .geometry(root)
            .filter(|geometry| !geometry.is_empty())
            .map_or(
                (self.output.width as i32, self.output.height as i32),
                |geometry| (geometry.width, geometry.height),
            );
        Some(Rect::new(-x, -y, size.0, size.1))
    }

    pub fn window_from_wire(&self, id: cm_desktop_wire::WindowId) -> Option<WindowKey> {
        self.windows.by_wire(id)
    }

    pub fn window(&self, key: WindowKey) -> Option<&Window> {
        self.windows.get(key)
    }
}
