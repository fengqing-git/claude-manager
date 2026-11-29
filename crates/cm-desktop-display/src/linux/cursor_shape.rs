//! `wp_cursor_shape_manager_v1`: pointer shapes by name, shown by this computer.

use cm_desktop_wire::CursorShape;
use wayland_protocols::wp::cursor_shape::v1::server::wp_cursor_shape_device_v1::{
    self, Shape, WpCursorShapeDeviceV1,
};
use wayland_protocols::wp::cursor_shape::v1::server::wp_cursor_shape_manager_v1::{
    self, WpCursorShapeManagerV1,
};
use wayland_server::{
    Client, DataInit, Dispatch, DisplayHandle, GlobalDispatch, New, Resource, WEnum,
};

use crate::linux::state::State;

impl GlobalDispatch<WpCursorShapeManagerV1, ()> for State {
    fn bind(
        _: &mut Self,
        _: &DisplayHandle,
        _: &Client,
        resource: New<WpCursorShapeManagerV1>,
        _: &(),
        data_init: &mut DataInit<'_, Self>,
    ) {
        data_init.init(resource, ());
    }
}

impl Dispatch<WpCursorShapeManagerV1, ()> for State {
    fn request(
        _: &mut Self,
        _: &Client,
        _: &WpCursorShapeManagerV1,
        request: wp_cursor_shape_manager_v1::Request,
        _: &(),
        _: &DisplayHandle,
        data_init: &mut DataInit<'_, Self>,
    ) {
        match request {
            wp_cursor_shape_manager_v1::Request::GetPointer {
                cursor_shape_device,
                ..
            } => {
                data_init.init(cursor_shape_device, ());
            }
            wp_cursor_shape_manager_v1::Request::GetTabletToolV2 {
                cursor_shape_device,
                ..
            } => {
                data_init.init(cursor_shape_device, ());
            }
            _ => {}
        }
    }
}

impl Dispatch<WpCursorShapeDeviceV1, ()> for State {
    fn request(
        state: &mut Self,
        _: &Client,
        device: &WpCursorShapeDeviceV1,
        request: wp_cursor_shape_device_v1::Request,
        _: &(),
        _: &DisplayHandle,
        _: &mut DataInit<'_, Self>,
    ) {
        if let wp_cursor_shape_device_v1::Request::SetShape { shape, .. } = request {
            if !state.has_pointer_focus(&device.id()) {
                return;
            }
            let shape = match shape {
                WEnum::Value(shape) => css_name(shape),
                WEnum::Unknown(_) => CursorShape::Default,
            };
            state.set_cursor(shape);
        }
    }
}

fn css_name(shape: Shape) -> CursorShape {
    match shape {
        Shape::ContextMenu => CursorShape::ContextMenu,
        Shape::Help => CursorShape::Help,
        Shape::Pointer => CursorShape::Pointer,
        Shape::Progress => CursorShape::Progress,
        Shape::Wait => CursorShape::Wait,
        Shape::Cell => CursorShape::Cell,
        Shape::Crosshair => CursorShape::Crosshair,
        Shape::Text => CursorShape::Text,
        Shape::VerticalText => CursorShape::VerticalText,
        Shape::Alias => CursorShape::Alias,
        Shape::Copy => CursorShape::Copy,
        Shape::Move => CursorShape::Move,
        Shape::NoDrop => CursorShape::NoDrop,
        Shape::NotAllowed => CursorShape::NotAllowed,
        Shape::Grab => CursorShape::Grab,
        Shape::Grabbing => CursorShape::Grabbing,
        Shape::EResize => CursorShape::EResize,
        Shape::NResize => CursorShape::NResize,
        Shape::NeResize => CursorShape::NeResize,
        Shape::NwResize => CursorShape::NwResize,
        Shape::SResize => CursorShape::SResize,
        Shape::SeResize => CursorShape::SeResize,
        Shape::SwResize => CursorShape::SwResize,
        Shape::WResize => CursorShape::WResize,
        Shape::EwResize => CursorShape::EwResize,
        Shape::NsResize => CursorShape::NsResize,
        Shape::NeswResize => CursorShape::NeswResize,
        Shape::NwseResize => CursorShape::NwseResize,
        Shape::ColResize => CursorShape::ColResize,
        Shape::RowResize => CursorShape::RowResize,
        Shape::AllScroll => CursorShape::AllScroll,
        Shape::ZoomIn => CursorShape::ZoomIn,
        Shape::ZoomOut => CursorShape::ZoomOut,
        _ => CursorShape::Default,
    }
}
