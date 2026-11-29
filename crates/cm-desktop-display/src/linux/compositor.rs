//! `wl_compositor`: surfaces, regions and frame callbacks.

use std::sync::Mutex;

use wayland_server::protocol::wl_callback::{self, WlCallback};
use wayland_server::protocol::wl_compositor::{self, WlCompositor};
use wayland_server::protocol::wl_region::{self, WlRegion};
use wayland_server::protocol::wl_surface::{self, WlSurface};
use wayland_server::{Client, DataInit, Dispatch, DisplayHandle, GlobalDispatch, New, Resource};

use crate::geometry::Rect;
use crate::linux::state::State;
use crate::linux::surface::{Region, Surface};

/// Damage rectangles one surface may queue before a commit; more become the whole surface.
const MAX_PENDING_DAMAGE: usize = 512;

impl GlobalDispatch<WlCompositor, ()> for State {
    fn bind(
        _: &mut Self,
        _: &DisplayHandle,
        _: &Client,
        resource: New<WlCompositor>,
        _: &(),
        data_init: &mut DataInit<'_, Self>,
    ) {
        data_init.init(resource, ());
    }
}

impl Dispatch<WlCompositor, ()> for State {
    fn request(
        state: &mut Self,
        _: &Client,
        _: &WlCompositor,
        request: wl_compositor::Request,
        _: &(),
        _: &DisplayHandle,
        data_init: &mut DataInit<'_, Self>,
    ) {
        match request {
            wl_compositor::Request::CreateSurface { id } => {
                let surface = data_init.init(id, ());
                state
                    .surfaces
                    .insert(surface.id(), Surface::new(surface.clone()));
            }
            wl_compositor::Request::CreateRegion { id } => {
                data_init.init(id, Mutex::new(Region::default()));
            }
            _ => {}
        }
    }
}

impl Dispatch<WlSurface, ()> for State {
    fn request(
        state: &mut Self,
        _: &Client,
        resource: &WlSurface,
        request: wl_surface::Request,
        _: &(),
        _: &DisplayHandle,
        data_init: &mut DataInit<'_, Self>,
    ) {
        let id = resource.id();
        if let wl_surface::Request::Commit = request {
            state.commit_surface(&id);
            return;
        }
        let Some(surface) = state.surfaces.get_mut(&id) else {
            return;
        };
        let pending = &mut surface.pending;
        match request {
            wl_surface::Request::Attach { buffer, x, y } => {
                if (x != 0 || y != 0) && resource.version() >= 5 {
                    resource.post_error(wl_surface::Error::InvalidOffset, "use wl_surface.offset");
                    return;
                }
                pending.buffer = Some(buffer);
            }
            wl_surface::Request::Damage {
                x,
                y,
                width,
                height,
            } => push_damage(&mut pending.surface_damage, Rect::new(x, y, width, height)),
            wl_surface::Request::DamageBuffer {
                x,
                y,
                width,
                height,
            } => push_damage(&mut pending.buffer_damage, Rect::new(x, y, width, height)),
            wl_surface::Request::Frame { callback } => {
                let callback = data_init.init(callback, ());
                pending.callbacks.push(callback);
            }
            wl_surface::Request::SetInputRegion { region } => {
                let region = region.and_then(|region| {
                    region
                        .data::<Mutex<Region>>()
                        .and_then(|data| data.lock().ok().map(|data| data.clone()))
                });
                pending.input_region = Some(region);
            }
            wl_surface::Request::SetBufferScale { scale } => {
                if scale < 1 {
                    resource.post_error(wl_surface::Error::InvalidScale, "scale below 1");
                    return;
                }
                pending.scale = Some(scale);
            }
            wl_surface::Request::SetBufferTransform { transform }
                if !matches!(
                    transform.into_result(),
                    Ok(wayland_server::protocol::wl_output::Transform::Normal)
                ) =>
            {
                eprintln!("cm-desktop-display: buffer transforms are not supported");
            }
            _ => {}
        }
    }

    fn destroyed(
        state: &mut Self,
        _: wayland_server::backend::ClientId,
        resource: &WlSurface,
        _: &(),
    ) {
        state.destroy_surface(&resource.id());
    }
}

fn push_damage(damage: &mut Vec<Rect>, rect: Rect) {
    if rect.is_empty() {
        return;
    }
    if damage.len() >= MAX_PENDING_DAMAGE {
        damage.clear();
        damage.push(Rect::new(0, 0, i32::MAX, i32::MAX));
        return;
    }
    damage.push(rect);
}

impl Dispatch<WlRegion, Mutex<Region>> for State {
    fn request(
        _: &mut Self,
        _: &Client,
        _: &WlRegion,
        request: wl_region::Request,
        region: &Mutex<Region>,
        _: &DisplayHandle,
        _: &mut DataInit<'_, Self>,
    ) {
        let Ok(mut region) = region.lock() else {
            return;
        };
        if region.parts.len() >= MAX_PENDING_DAMAGE {
            return;
        }
        match request {
            wl_region::Request::Add {
                x,
                y,
                width,
                height,
            } => region.parts.push((true, Rect::new(x, y, width, height))),
            wl_region::Request::Subtract {
                x,
                y,
                width,
                height,
            } => region.parts.push((false, Rect::new(x, y, width, height))),
            _ => {}
        }
    }
}

impl Dispatch<WlCallback, ()> for State {
    fn request(
        _: &mut Self,
        _: &Client,
        _: &WlCallback,
        _: wl_callback::Request,
        _: &(),
        _: &DisplayHandle,
        _: &mut DataInit<'_, Self>,
    ) {
    }
}
