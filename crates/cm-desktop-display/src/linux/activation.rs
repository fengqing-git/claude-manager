//! `xdg_activation_v1`: the app asking for one of its windows to come forward.

use std::collections::VecDeque;

use cm_desktop_wire::WindowAction;
use wayland_protocols::xdg::activation::v1::server::xdg_activation_token_v1::{
    self, XdgActivationTokenV1,
};
use wayland_protocols::xdg::activation::v1::server::xdg_activation_v1::{self, XdgActivationV1};
use wayland_server::{Client, DataInit, Dispatch, DisplayHandle, GlobalDispatch, New, Resource};

use crate::linux::state::State;

/// Tokens handed out and not used yet; older ones expire.
const MAX_TOKENS: usize = 32;

#[derive(Default)]
pub(crate) struct Activation {
    tokens: VecDeque<String>,
    issued: u64,
}

impl GlobalDispatch<XdgActivationV1, ()> for State {
    fn bind(
        _: &mut Self,
        _: &DisplayHandle,
        _: &Client,
        resource: New<XdgActivationV1>,
        _: &(),
        data_init: &mut DataInit<'_, Self>,
    ) {
        data_init.init(resource, ());
    }
}

impl Dispatch<XdgActivationV1, ()> for State {
    fn request(
        state: &mut Self,
        _: &Client,
        _: &XdgActivationV1,
        request: xdg_activation_v1::Request,
        _: &(),
        _: &DisplayHandle,
        data_init: &mut DataInit<'_, Self>,
    ) {
        match request {
            xdg_activation_v1::Request::GetActivationToken { id } => {
                data_init.init(id, ());
            }
            xdg_activation_v1::Request::Activate { token, surface } => {
                let Some(index) = state
                    .activation
                    .tokens
                    .iter()
                    .position(|known| *known == token)
                else {
                    return;
                };
                state.activation.tokens.remove(index);
                if let Some(key) = state.window_of_surface(&surface.id()) {
                    let toplevel = state.windows.root(key);
                    state.request(toplevel, WindowAction::Activate);
                }
            }
            _ => {}
        }
    }
}

impl Dispatch<XdgActivationTokenV1, ()> for State {
    fn request(
        state: &mut Self,
        _: &Client,
        token: &XdgActivationTokenV1,
        request: xdg_activation_token_v1::Request,
        _: &(),
        _: &DisplayHandle,
        _: &mut DataInit<'_, Self>,
    ) {
        if let xdg_activation_token_v1::Request::Commit = request {
            let activation = &mut state.activation;
            activation.issued += 1;
            let value = format!(
                "cm-desktop-{}-{}",
                activation.issued,
                crate::linux::state::now_ms()
            );
            if activation.tokens.len() >= MAX_TOKENS {
                activation.tokens.pop_front();
            }
            activation.tokens.push_back(value.clone());
            token.done(value);
        }
    }
}
