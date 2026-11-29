//! One `wl_output` with this computer's screen size and scale (and its `zxdg_output_v1`).

use wayland_protocols::xdg::xdg_output::zv1::server::zxdg_output_manager_v1::{
    self, ZxdgOutputManagerV1,
};
use wayland_protocols::xdg::xdg_output::zv1::server::zxdg_output_v1::{self, ZxdgOutputV1};
use wayland_server::backend::ClientId;
use wayland_server::protocol::wl_output::{self, Mode, Subpixel, Transform, WlOutput};
use wayland_server::{Client, DataInit, Dispatch, DisplayHandle, GlobalDispatch, New, Resource};

use crate::linux::state::State;
use crate::linux::window::WindowKey;

const NAME: &str = "CM-1";
const DESCRIPTION: &str = "Claude Manager window";
/// Millihertz.
const REFRESH: i32 = 60_000;

/// `DESKTOP_DISPLAY_REFRESH_MHZ` overrides the refresh rate told to apps, for measuring.
fn refresh() -> i32 {
    std::env::var("DESKTOP_DISPLAY_REFRESH_MHZ")
        .ok()
        .and_then(|value| value.parse().ok())
        .filter(|value| (1_000..=480_000).contains(value))
        .unwrap_or(REFRESH)
}

/// How often the screen told to apps refreshes.
pub(crate) fn frame_interval() -> std::time::Duration {
    static INTERVAL: std::sync::OnceLock<std::time::Duration> = std::sync::OnceLock::new();
    *INTERVAL.get_or_init(|| {
        std::time::Duration::from_nanos(1_000_000_000_000 / refresh().max(1) as u64)
    })
}

pub(crate) struct Output {
    /// Logical pixels.
    pub width: u32,
    pub height: u32,
    pub scale: u32,
    outputs: Vec<WlOutput>,
    xdg_outputs: Vec<ZxdgOutputV1>,
}

impl Output {
    pub fn new(scale: u32, width: u32, height: u32) -> Self {
        Self {
            width: width.max(1),
            height: height.max(1),
            scale: scale.max(1),
            outputs: Vec::new(),
            xdg_outputs: Vec::new(),
        }
    }

    fn send(&self, output: &WlOutput) {
        let (width, height) = (self.width as i32, self.height as i32);
        // A 110 dpi screen's millimetres, from logical pixels.
        let millimetres = |pixels: i32| pixels * 254 / 1100;
        output.geometry(
            0,
            0,
            millimetres(width),
            millimetres(height),
            Subpixel::Unknown,
            "Claude Manager".into(),
            "Window".into(),
            Transform::Normal,
        );
        output.mode(
            Mode::Current | Mode::Preferred,
            width * self.scale as i32,
            height * self.scale as i32,
            refresh(),
        );
        if output.version() >= 2 {
            output.scale(self.scale as i32);
        }
        if output.version() >= 4 {
            output.name(NAME.into());
            output.description(DESCRIPTION.into());
        }
    }

    fn send_xdg(&self, xdg_output: &ZxdgOutputV1) {
        xdg_output.logical_position(0, 0);
        xdg_output.logical_size(self.width as i32, self.height as i32);
        if xdg_output.version() >= 2 {
            xdg_output.name(NAME.into());
            xdg_output.description(DESCRIPTION.into());
        }
        if xdg_output.version() < 3 {
            xdg_output.done();
        }
    }

    fn done(output: &WlOutput) {
        if output.version() >= 2 {
            output.done();
        }
    }

    /// This computer's screen changed: every client hears the new size and scale.
    pub fn update(&mut self, scale: u32, width: u32, height: u32) {
        *self = Self {
            width: width.max(1),
            height: height.max(1),
            scale: scale.max(1),
            outputs: std::mem::take(&mut self.outputs),
            xdg_outputs: std::mem::take(&mut self.xdg_outputs),
        };
        for output in &self.outputs {
            self.send(output);
        }
        for xdg_output in &self.xdg_outputs {
            self.send_xdg(xdg_output);
        }
        for output in &self.outputs {
            Self::done(output);
        }
    }
}

impl GlobalDispatch<WlOutput, ()> for State {
    fn bind(
        state: &mut Self,
        _: &DisplayHandle,
        _: &Client,
        resource: New<WlOutput>,
        _: &(),
        data_init: &mut DataInit<'_, Self>,
    ) {
        let output = data_init.init(resource, ());
        state.output.send(&output);
        Output::done(&output);
        state.output.outputs.push(output);
    }
}

impl Dispatch<WlOutput, ()> for State {
    fn request(
        _: &mut Self,
        _: &Client,
        _: &WlOutput,
        _: wl_output::Request,
        _: &(),
        _: &DisplayHandle,
        _: &mut DataInit<'_, Self>,
    ) {
    }

    fn destroyed(state: &mut Self, _: ClientId, output: &WlOutput, _: &()) {
        state
            .output
            .outputs
            .retain(|other| other.id() != output.id());
    }
}

impl GlobalDispatch<ZxdgOutputManagerV1, ()> for State {
    fn bind(
        _: &mut Self,
        _: &DisplayHandle,
        _: &Client,
        resource: New<ZxdgOutputManagerV1>,
        _: &(),
        data_init: &mut DataInit<'_, Self>,
    ) {
        data_init.init(resource, ());
    }
}

impl Dispatch<ZxdgOutputManagerV1, ()> for State {
    fn request(
        state: &mut Self,
        _: &Client,
        _: &ZxdgOutputManagerV1,
        request: zxdg_output_manager_v1::Request,
        _: &(),
        _: &DisplayHandle,
        data_init: &mut DataInit<'_, Self>,
    ) {
        if let zxdg_output_manager_v1::Request::GetXdgOutput { id, output } = request {
            let xdg_output = data_init.init(id, ());
            state.output.send_xdg(&xdg_output);
            if xdg_output.version() >= 3 {
                Output::done(&output);
            }
            state.output.xdg_outputs.push(xdg_output);
        }
    }
}

impl Dispatch<ZxdgOutputV1, ()> for State {
    fn request(
        _: &mut Self,
        _: &Client,
        _: &ZxdgOutputV1,
        _: zxdg_output_v1::Request,
        _: &(),
        _: &DisplayHandle,
        _: &mut DataInit<'_, Self>,
    ) {
    }

    fn destroyed(state: &mut Self, _: ClientId, xdg_output: &ZxdgOutputV1, _: &()) {
        state
            .output
            .xdg_outputs
            .retain(|other| other.id() != xdg_output.id());
    }
}

impl State {
    /// Tells a newly shown window's surface it is on the output, so it renders at its scale.
    pub fn enter_output(&mut self, key: WindowKey) {
        let Some(surface_id) = self.windows.get(key).map(|window| window.surface.clone()) else {
            return;
        };
        let Some(surface) = self.surfaces.get_mut(&surface_id) else {
            return;
        };
        if surface.has_entered_output {
            return;
        }
        surface.has_entered_output = true;
        for output in &self.output.outputs {
            if output.id().same_client_as(&surface.resource.id()) {
                surface.resource.enter(output);
            }
        }
        if surface.resource.version() >= 6 {
            surface
                .resource
                .preferred_buffer_scale(self.output.scale as i32);
        }
    }

    pub fn update_output(&mut self, scale: u32, width: u32, height: u32) {
        self.output.update(scale, width, height);
        for surface in self.surfaces.values() {
            if surface.has_entered_output && surface.resource.version() >= 6 {
                surface.resource.preferred_buffer_scale(scale as i32);
            }
        }
    }
}
