//! `wp_fractional_scale_manager_v1`: each surface that asks hears the scale to render at, in
//! 120ths, before its first configure and again whenever this computer's scale changes. There
//! is one output, so popups render at their toplevel's scale. Offered with fractional scales
//! only.

use wayland_protocols::wp::fractional_scale::v1::server::wp_fractional_scale_manager_v1::{
    self, WpFractionalScaleManagerV1,
};
use wayland_protocols::wp::fractional_scale::v1::server::wp_fractional_scale_v1::{
    self, WpFractionalScaleV1,
};
use wayland_server::backend::{ClientId, ObjectId};
use wayland_server::{Client, DataInit, Dispatch, DisplayHandle, GlobalDispatch, New, Resource};

use crate::linux::state::{State, trace};

impl GlobalDispatch<WpFractionalScaleManagerV1, ()> for State {
    fn bind(
        _: &mut Self,
        _: &DisplayHandle,
        _: &Client,
        resource: New<WpFractionalScaleManagerV1>,
        _: &(),
        data_init: &mut DataInit<'_, Self>,
    ) {
        data_init.init(resource, ());
    }
}

impl Dispatch<WpFractionalScaleManagerV1, ()> for State {
    fn request(
        state: &mut Self,
        _: &Client,
        resource: &WpFractionalScaleManagerV1,
        request: wp_fractional_scale_manager_v1::Request,
        _: &(),
        _: &DisplayHandle,
        data_init: &mut DataInit<'_, Self>,
    ) {
        if let wp_fractional_scale_manager_v1::Request::GetFractionalScale { id, surface } = request
        {
            let surface = surface.id();
            let Some(entry) = state.surfaces.get_mut(&surface) else {
                data_init.init(id, surface);
                return;
            };
            if entry.fractional.is_some() {
                resource.post_error(
                    wp_fractional_scale_manager_v1::Error::FractionalScaleExists,
                    "the surface has a fractional scale",
                );
                return;
            }
            let fractional = data_init.init(id, surface);
            let scale = state.output.scale;
            fractional.preferred_scale(scale.get_120());
            trace(&format!("a surface asked for its scale: {scale}"));
            entry.fractional = Some(fractional);
        }
    }
}

impl Dispatch<WpFractionalScaleV1, ObjectId> for State {
    fn request(
        _: &mut Self,
        _: &Client,
        _: &WpFractionalScaleV1,
        _: wp_fractional_scale_v1::Request,
        _: &ObjectId,
        _: &DisplayHandle,
        _: &mut DataInit<'_, Self>,
    ) {
    }

    fn destroyed(
        state: &mut Self,
        _: ClientId,
        resource: &WpFractionalScaleV1,
        surface: &ObjectId,
    ) {
        if let Some(entry) = state.surfaces.get_mut(surface)
            && entry
                .fractional
                .as_ref()
                .is_some_and(|fractional| fractional.id() == resource.id())
        {
            entry.fractional = None;
        }
    }
}

impl State {
    /// Every surface that asked hears the scale to render at now.
    pub fn tell_fractional_scale(&self) {
        let scale = self.output.scale.get_120();
        for surface in self.surfaces.values() {
            if let Some(fractional) = &surface.fractional {
                fractional.preferred_scale(scale);
            }
        }
    }
}
