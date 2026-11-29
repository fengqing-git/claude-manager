//! `xdg_toplevel`: titles, size limits and what the app asks of its window's frame.

use cm_desktop_wire::{Edge, ToHost, WindowAction};
use wayland_protocols::xdg::shell::server::xdg_toplevel::{self, ResizeEdge, XdgToplevel};
use wayland_server::{Client, DataInit, Dispatch, DisplayHandle, WEnum};

use crate::linux::state::State;
use crate::linux::window::WindowKey;

impl Dispatch<XdgToplevel, WindowKey> for State {
    fn request(
        state: &mut Self,
        _: &Client,
        _: &XdgToplevel,
        request: xdg_toplevel::Request,
        key: &WindowKey,
        _: &DisplayHandle,
        _: &mut DataInit<'_, Self>,
    ) {
        let key = *key;
        match request {
            xdg_toplevel::Request::SetTitle { title } => state.set_title(key, title),
            xdg_toplevel::Request::SetMinSize { width, height } => {
                if let Some(toplevel) = state.windows.get_mut(key).and_then(|w| w.toplevel_mut()) {
                    toplevel.pending_limits.min = (width.max(0), height.max(0));
                }
            }
            xdg_toplevel::Request::SetMaxSize { width, height } => {
                if let Some(toplevel) = state.windows.get_mut(key).and_then(|w| w.toplevel_mut()) {
                    toplevel.pending_limits.max = (width.max(0), height.max(0));
                }
            }
            xdg_toplevel::Request::Move { serial, .. } => {
                if state.seat.is_recent_press(serial) {
                    state.seat.end_implicit_grab();
                    state.request(key, WindowAction::Move);
                }
            }
            xdg_toplevel::Request::Resize { serial, edges, .. } => {
                let edge = match edges {
                    WEnum::Value(edges) => edge(edges),
                    WEnum::Unknown(_) => None,
                };
                if let Some(edge) = edge
                    && state.seat.is_recent_press(serial)
                {
                    state.seat.end_implicit_grab();
                    state.request(key, WindowAction::Resize { edge });
                }
            }
            xdg_toplevel::Request::SetMaximized => state.request(key, WindowAction::Maximize),
            xdg_toplevel::Request::UnsetMaximized => state.request(key, WindowAction::Unmaximize),
            xdg_toplevel::Request::SetFullscreen { .. } => {
                state.request(key, WindowAction::Fullscreen);
            }
            xdg_toplevel::Request::UnsetFullscreen => {
                state.request(key, WindowAction::Unfullscreen);
            }
            xdg_toplevel::Request::SetMinimized => state.request(key, WindowAction::Minimize),
            _ => {}
        }
    }

    fn destroyed(
        state: &mut Self,
        _: wayland_server::backend::ClientId,
        _: &XdgToplevel,
        key: &WindowKey,
    ) {
        state.close_window(*key);
    }
}

impl State {
    pub(crate) fn request(&mut self, key: WindowKey, action: WindowAction) {
        if let Some(id) = self.windows.get(key).and_then(|window| window.wire) {
            self.send(&ToHost::Request { id, action });
        }
    }
}

fn edge(edges: ResizeEdge) -> Option<Edge> {
    Some(match edges {
        ResizeEdge::Top => Edge::Top,
        ResizeEdge::Bottom => Edge::Bottom,
        ResizeEdge::Left => Edge::Left,
        ResizeEdge::Right => Edge::Right,
        ResizeEdge::TopLeft => Edge::TopLeft,
        ResizeEdge::TopRight => Edge::TopRight,
        ResizeEdge::BottomLeft => Edge::BottomLeft,
        ResizeEdge::BottomRight => Edge::BottomRight,
        _ => return None,
    })
}
