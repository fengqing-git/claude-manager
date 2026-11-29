//! `zxdg_decoration_manager_v1`: window frames are this computer's, so the answer is always
//! server-side.

use wayland_protocols::xdg::decoration::zv1::server::zxdg_decoration_manager_v1::{
    self, ZxdgDecorationManagerV1,
};
use wayland_protocols::xdg::decoration::zv1::server::zxdg_toplevel_decoration_v1::{
    self, Mode, ZxdgToplevelDecorationV1,
};
use wayland_server::backend::ClientId;
use wayland_server::{Client, DataInit, Dispatch, DisplayHandle, GlobalDispatch, New, Resource};

use crate::linux::state::State;
use crate::linux::window::WindowKey;

impl GlobalDispatch<ZxdgDecorationManagerV1, ()> for State {
    fn bind(
        _: &mut Self,
        _: &DisplayHandle,
        _: &Client,
        resource: New<ZxdgDecorationManagerV1>,
        _: &(),
        data_init: &mut DataInit<'_, Self>,
    ) {
        data_init.init(resource, ());
    }
}

impl Dispatch<ZxdgDecorationManagerV1, ()> for State {
    fn request(
        state: &mut Self,
        _: &Client,
        _: &ZxdgDecorationManagerV1,
        request: zxdg_decoration_manager_v1::Request,
        _: &(),
        _: &DisplayHandle,
        data_init: &mut DataInit<'_, Self>,
    ) {
        if let zxdg_decoration_manager_v1::Request::GetToplevelDecoration { id, toplevel } = request
        {
            let Some(key) = toplevel.data::<WindowKey>().copied() else {
                return;
            };
            let decoration = data_init.init(id, key);
            if let Some(entry) = state
                .windows
                .get_mut(key)
                .and_then(|window| window.toplevel_mut())
            {
                entry.decoration = Some(decoration);
            }
        }
    }
}

impl Dispatch<ZxdgToplevelDecorationV1, WindowKey> for State {
    fn request(
        state: &mut Self,
        _: &Client,
        decoration: &ZxdgToplevelDecorationV1,
        request: zxdg_toplevel_decoration_v1::Request,
        key: &WindowKey,
        _: &DisplayHandle,
        _: &mut DataInit<'_, Self>,
    ) {
        if matches!(
            request,
            zxdg_toplevel_decoration_v1::Request::SetMode { .. }
                | zxdg_toplevel_decoration_v1::Request::UnsetMode
        ) {
            let serial = state.next_serial();
            let Some(window) = state.windows.get_mut(*key) else {
                return;
            };
            decoration.configure(Mode::ServerSide);
            if window.is_configure_sent {
                window.xdg_surface.configure(serial);
                window.last_configure = serial;
            }
        }
    }

    fn destroyed(state: &mut Self, _: ClientId, _: &ZxdgToplevelDecorationV1, key: &WindowKey) {
        if let Some(toplevel) = state
            .windows
            .get_mut(*key)
            .and_then(|window| window.toplevel_mut())
        {
            toplevel.decoration = None;
        }
    }
}
