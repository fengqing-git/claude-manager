//! `wp_viewporter`: a surface's crop (`set_source`) and size (`set_destination`), which is how
//! apps rendering at a fractional scale show their buffers. Offered with fractional scales only.

use wayland_protocols::wp::viewporter::server::wp_viewport::{self, WpViewport};
use wayland_protocols::wp::viewporter::server::wp_viewporter::{self, WpViewporter};
use wayland_server::backend::{ClientId, ObjectId};
use wayland_server::{Client, DataInit, Dispatch, DisplayHandle, GlobalDispatch, New, Resource};

use crate::linux::state::State;
use crate::scale::FIXED_ONE;
use crate::viewport::Fixed;

impl GlobalDispatch<WpViewporter, ()> for State {
    fn bind(
        _: &mut Self,
        _: &DisplayHandle,
        _: &Client,
        resource: New<WpViewporter>,
        _: &(),
        data_init: &mut DataInit<'_, Self>,
    ) {
        data_init.init(resource, ());
    }
}

impl Dispatch<WpViewporter, ()> for State {
    fn request(
        state: &mut Self,
        _: &Client,
        resource: &WpViewporter,
        request: wp_viewporter::Request,
        _: &(),
        _: &DisplayHandle,
        data_init: &mut DataInit<'_, Self>,
    ) {
        if let wp_viewporter::Request::GetViewport { id, surface } = request {
            let surface = surface.id();
            if let Some(entry) = state.surfaces.get_mut(&surface) {
                if entry.has_viewport {
                    resource.post_error(
                        wp_viewporter::Error::ViewportExists,
                        "the surface has a viewport",
                    );
                    return;
                }
                entry.has_viewport = true;
            }
            data_init.init(id, surface);
        }
    }
}

impl Dispatch<WpViewport, ObjectId> for State {
    fn request(
        state: &mut Self,
        _: &Client,
        resource: &WpViewport,
        request: wp_viewport::Request,
        surface: &ObjectId,
        _: &DisplayHandle,
        _: &mut DataInit<'_, Self>,
    ) {
        let Some(entry) = state.surfaces.get_mut(surface) else {
            if !matches!(request, wp_viewport::Request::Destroy) {
                resource.post_error(wp_viewport::Error::NoSurface, "the surface is gone");
            }
            return;
        };
        let pending = &mut entry.pending;
        match request {
            wp_viewport::Request::SetSource {
                x,
                y,
                width,
                height,
            } => {
                if [x, y, width, height] == [-1.0; 4] {
                    pending.source = Some(None);
                } else if x < 0.0 || y < 0.0 || width <= 0.0 || height <= 0.0 {
                    resource.post_error(wp_viewport::Error::BadValue, "a source out of range");
                } else {
                    pending.source = Some(Some(Fixed {
                        x: fixed(x),
                        y: fixed(y),
                        width: fixed(width),
                        height: fixed(height),
                    }));
                }
            }
            wp_viewport::Request::SetDestination { width, height } => {
                if (width, height) == (-1, -1) {
                    pending.destination = Some(None);
                } else if width <= 0 || height <= 0 {
                    resource.post_error(wp_viewport::Error::BadValue, "an empty destination");
                } else {
                    pending.destination = Some(Some((width, height)));
                }
            }
            _ => {}
        }
    }

    /// The crop and size go with the next commit.
    fn destroyed(state: &mut Self, _: ClientId, _: &WpViewport, surface: &ObjectId) {
        if let Some(entry) = state.surfaces.get_mut(surface) {
            entry.has_viewport = false;
            entry.pending.source = Some(None);
            entry.pending.destination = Some(None);
        }
    }
}

/// A `wl_fixed` as the 256ths it is.
fn fixed(value: f64) -> i64 {
    (value * FIXED_ONE as f64).round() as i64
}
