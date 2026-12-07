//! Frames to this computer: up to `State::frames_in_flight` per window unanswered; the rest of
//! the changes wait for a place.

use std::collections::HashMap;

use cm_desktop_wire::MAX_BUFFER_SIDE;
use wayland_server::backend::ObjectId;

use crate::canvas::{Layer, Shared};
use crate::frame::{FramePlan, fit_rects, take_up_to};
use crate::geometry::Rect;
use crate::linux::commit::MAX_SUBSURFACE_DEPTH;
use crate::linux::frame_out::{FrameJob, FrameLog, Unsent};
use crate::linux::state::State;
use crate::linux::surface::{Role, Surface};
use crate::linux::window::{Window, WindowKey};
use crate::scale::{Scale, place};
use crate::timing;

impl State {
    pub fn try_send_frame(&mut self, key: WindowKey) {
        if self.repaints.is_hidden(key) {
            return;
        }
        let Some(geometry) = self.geometry(key) else {
            return;
        };
        let limit = self.frames_in_flight;
        let highest = self.told.highest();
        let is_fractional = self.output.is_fractional;
        let Some(window) = self.windows.get_mut(key) else {
            return;
        };
        let Some(id) = window.wire else {
            return;
        };
        if !window.in_flight.has_room(limit) || window.damage.is_empty() {
            return;
        }
        let Some(root) = self.surfaces.get(&window.surface) else {
            return;
        };
        let scale = root.drawn_scale;
        let width = scale.ceil(geometry.width);
        let height = scale.ceil(geometry.height);
        if width <= 0
            || height <= 0
            || width > MAX_BUFFER_SIDE as i32
            || height > MAX_BUFFER_SIDE as i32
            || scale > highest
        {
            window.damage.clear();
            return;
        }
        let bounds = Rect::from_size(width, height);
        let size = (scale.get_120(), width as u32, height as u32);
        if window.frame_size != Some(size) {
            window.damage.clear();
            window.damage.add(bounds);
            window.frame_cap = None;
        }
        window.damage.clip(&bounds);
        let mut rects = fit_rects(window.damage.take(), width, height);
        if let Some(cap) = window.frame_cap {
            // Too much for one frame before: the rest waits for the next ones.
            let (now, later) = take_up_to(rects, cap);
            for rect in later {
                window.damage.add(rect);
            }
            rects = now;
        }
        if rects.is_empty() {
            return;
        }
        let started = timing::is_on().then(timing::now_us);
        let mut layers = Vec::new();
        collect_layers(
            &self.surfaces,
            &window.surface,
            (-geometry.x, -geometry.y),
            scale,
            0,
            &mut layers,
        );
        let layers: Vec<Shared> = layers.iter().map(Shared::from).collect();
        window.frame_serial += 1;
        window.in_flight.sent(
            window.frame_serial,
            std::time::Instant::now(),
            crate::linux::output::frame_interval(),
        );
        window.frame_size = Some(size);
        let log = started.map(|started| {
            let frame = std::mem::take(&mut window.times);
            let queued_at = timing::now_us();
            FrameLog {
                queued_at,
                collect_us: queued_at.saturating_sub(started),
                app_us: frame.app_us(),
                commits: frame.commits,
                in_flight: window.in_flight.len(),
            }
        });
        // An app slowed by the round trip may draw the next frame while this one travels.
        if window.in_flight.may_draw_ahead(limit) {
            release_callbacks(window);
        }
        self.host.send_frame(FrameJob {
            plan: FramePlan {
                id,
                serial: window.frame_serial,
                scale: scale.whole_up(),
                scale_120: is_fractional.then_some(scale.get_120()),
                width: width as u32,
                height: height as u32,
                rects,
            },
            layers,
            log,
        });
    }

    /// The writer could not encode a frame (it would not fit a message): its rectangles go out
    /// again in frames of half its size, halving again until they fit.
    pub fn frame_unsent(&mut self, unsent: Unsent) {
        let Some(key) = self.window_from_wire(unsent.id) else {
            return;
        };
        let Some(window) = self.windows.get_mut(key) else {
            return;
        };
        let refresh = crate::linux::output::frame_interval();
        if !window
            .in_flight
            .answered(unsent.serial, std::time::Instant::now(), refresh)
        {
            return;
        }
        if window.frame_size != Some(unsent.size) {
            // The window has another size by now: its next frame is whole anyway, and a limit
            // from the old size means nothing for the new one.
            self.settle_callbacks(key);
            self.try_send_frame(key);
            return;
        }
        let bytes: usize = unsent
            .rects
            .iter()
            .map(|rect| rect.area().max(0) as usize * 4)
            .sum();
        let cap = (bytes / 2).max(1);
        window.frame_cap = Some(window.frame_cap.map_or(cap, |old| old.min(cap)));
        for rect in unsent.rects {
            window.damage.add(rect);
        }
        self.settle_callbacks(key);
        self.try_send_frame(key);
    }

    /// This computer showed a frame: the window may draw and send its next one.
    pub fn frame_done(&mut self, key: WindowKey, serial: u64) {
        let Some(window) = self.windows.get_mut(key) else {
            return;
        };
        let refresh = crate::linux::output::frame_interval();
        if !window
            .in_flight
            .answered(serial, std::time::Instant::now(), refresh)
        {
            return;
        }
        if timing::is_on() {
            timing::line(format_args!(
                "done w={} s={serial} callbacks={} pending={} in_flight={}",
                window.wire.unwrap_or_default(),
                window.callbacks.len(),
                !window.damage.is_empty(),
                window.in_flight.len()
            ));
        }
        release_callbacks(window);
        self.try_send_frame(key);
    }

    /// Callbacks no frame will release go to the idle tick.
    pub fn settle_callbacks(&mut self, key: WindowKey) {
        let Some(window) = self.windows.get_mut(key) else {
            return;
        };
        // Held while frames travel: released by the next answer to any of this window's
        // frames (it frees a place), or when drawing ahead, as soon as a frame goes out with a
        // place free behind it.
        let is_waiting = window.wire.is_some() && !window.in_flight.is_empty();
        if is_waiting || window.callbacks.is_empty() {
            return;
        }
        let callbacks = std::mem::take(&mut window.callbacks);
        self.defer_callbacks(callbacks);
    }
}

/// The app may draw its next frame.
fn release_callbacks(window: &mut Window) {
    if window.callbacks.is_empty() {
        return;
    }
    window.in_flight.released(std::time::Instant::now());
    if timing::is_on() {
        window.times.released_at = Some(timing::now_us());
    }
    State::fire_callbacks(std::mem::take(&mut window.callbacks));
}

/// The surface and its subsurfaces bottom to top, placed in window buffer pixels; `offset`
/// is the surface's corner from the window's, logical pixels. Surfaces drawn at another scale
/// than the window's are left out.
fn collect_layers<'a>(
    surfaces: &'a HashMap<ObjectId, Surface>,
    id: &ObjectId,
    offset: (i32, i32),
    scale: Scale,
    depth: usize,
    layers: &mut Vec<Layer<'a>>,
) {
    if depth > MAX_SUBSURFACE_DEPTH {
        return;
    }
    let Some(surface) = surfaces.get(id) else {
        return;
    };
    let child = |child: &ObjectId, layers: &mut Vec<Layer<'a>>| {
        if let Some(Role::Subsurface(subsurface)) = surfaces.get(child).map(|child| &child.role) {
            let offset = (
                offset.0.saturating_add(subsurface.x),
                offset.1.saturating_add(subsurface.y),
            );
            collect_layers(surfaces, child, offset, scale, depth + 1, layers);
        }
    };
    for below in &surface.below {
        child(below, layers);
    }
    if surface.has_content && surface.drawn_scale == scale {
        let (x, y) = place(offset, surface.mapping.origin(), scale);
        let shown = surface.mapping.shown_pixels();
        layers.push(Layer::cropped(&surface.canvas, x, y, shown));
    }
    for above in &surface.above {
        child(above, layers);
    }
}
