//! A `wl_surface`: its double-buffered state and the pixels it last committed.

use std::sync::atomic::{AtomicU64, Ordering};

use cm_desktop_wire::MAX_SCALE;
use wayland_protocols::wp::fractional_scale::v1::server::wp_fractional_scale_v1::WpFractionalScaleV1;
use wayland_protocols::xdg::shell::server::xdg_surface::XdgSurface;
use wayland_server::Resource;
use wayland_server::backend::ObjectId;
use wayland_server::protocol::wl_buffer::WlBuffer;
use wayland_server::protocol::wl_callback::WlCallback;
use wayland_server::protocol::wl_surface::WlSurface;

use crate::canvas::{Canvas, Source};
use crate::geometry::Rect;
use crate::linux::shm::ShmBuffer;
use crate::linux::window::WindowKey;
use crate::roles::RoleKind;
use crate::scale::Scale;
use crate::viewport::{Fixed, Mapping, Viewport};

/// Commits that had to copy a whole canvas because a frame still held it, this session.
static SHARED_COPIES: AtomicU64 = AtomicU64::new(0);

#[derive(Debug, Clone, Default)]
pub(crate) struct Region {
    /// Added (true) or subtracted rectangles, in order.
    pub parts: Vec<(bool, Rect)>,
}

impl Region {
    pub fn contains(&self, x: f64, y: f64) -> bool {
        self.parts.iter().fold(false, |inside, (is_add, rect)| {
            if rect.contains_point(x, y) {
                *is_add
            } else {
                inside
            }
        })
    }
}

#[derive(Default)]
pub(crate) struct Pending {
    /// `Some(None)` detaches the buffer.
    pub buffer: Option<Option<WlBuffer>>,
    pub surface_damage: Vec<Rect>,
    pub buffer_damage: Vec<Rect>,
    pub callbacks: Vec<WlCallback>,
    pub scale: Option<i32>,
    pub input_region: Option<Option<Region>>,
    /// `wp_viewport` requests; `Some(None)` unsets.
    pub source: Option<Option<Fixed>>,
    pub destination: Option<Option<(i32, i32)>>,
}

pub(crate) struct Subsurface {
    pub parent: ObjectId,
    pub x: i32,
    pub y: i32,
}

pub(crate) enum Role {
    None,
    Cursor,
    Subsurface(Subsurface),
    Xdg {
        xdg_surface: XdgSurface,
        window: Option<WindowKey>,
    },
}

pub(crate) struct Surface {
    pub resource: WlSurface,
    pub pending: Pending,
    pub canvas: Canvas,
    /// `wl_surface.set_buffer_scale`.
    pub scale: i32,
    pub viewport: Viewport,
    /// How the committed buffer lands on the surface.
    pub mapping: Mapping,
    /// Buffer pixels per logical pixel of the committed buffer.
    pub drawn_scale: Scale,
    pub has_viewport: bool,
    pub fractional: Option<WpFractionalScaleV1>,
    pub has_content: bool,
    pub role: Role,
    pub input_region: Option<Region>,
    /// Subsurfaces under and over this surface, bottom first.
    pub below: Vec<ObjectId>,
    pub above: Vec<ObjectId>,
    pub has_entered_output: bool,
}

/// What a commit changed.
pub(crate) struct Committed {
    /// Buffer pixels whose content changed.
    pub damage: Vec<Rect>,
    pub is_unmapped: bool,
    pub is_resized: bool,
    /// Drawn at another scale in a buffer of the same size.
    pub is_rescaled_in_place: bool,
    pub callbacks: Vec<WlCallback>,
}

impl Surface {
    pub fn new(resource: WlSurface) -> Self {
        Self {
            resource,
            pending: Pending::default(),
            canvas: Canvas::default(),
            scale: 1,
            viewport: Viewport::default(),
            mapping: Mapping::default(),
            drawn_scale: Scale::ONE,
            has_viewport: false,
            fractional: None,
            has_content: false,
            role: Role::None,
            input_region: None,
            below: Vec::new(),
            above: Vec::new(),
            has_entered_output: false,
        }
    }

    /// Size in logical pixels.
    pub fn logical_size(&self) -> (i32, i32) {
        self.mapping.logical
    }

    pub fn role_kind(&self) -> RoleKind {
        match self.role {
            Role::None => RoleKind::Free,
            Role::Cursor => RoleKind::Cursor,
            Role::Subsurface(_) => RoleKind::Subsurface,
            Role::Xdg { .. } => RoleKind::Xdg,
        }
    }

    /// A reused surface starts its new role without the old role's pixels.
    pub fn forget_content(&mut self) {
        self.has_content = false;
        self.canvas.resize(0, 0);
        self.mapping = Mapping::default();
    }

    pub fn window(&self) -> Option<WindowKey> {
        match &self.role {
            Role::Xdg { window, .. } => *window,
            _ => None,
        }
    }

    pub fn accepts_input_at(&self, x: f64, y: f64) -> bool {
        let (width, height) = self.logical_size();
        Rect::from_size(width, height).contains_point(x, y)
            && self
                .input_region
                .as_ref()
                .is_none_or(|region| region.contains(x, y))
    }

    /// Applies the pending state: copies the changed pixels out of a new buffer and releases
    /// it at once. `told` are the scales clients were told lately.
    pub fn commit(&mut self, told: &[Scale]) -> Committed {
        let pending = std::mem::take(&mut self.pending);
        let old_size = self.size();
        let had_content = self.has_content;
        if let Some(scale) = pending.scale {
            self.scale = scale.clamp(1, MAX_SCALE as i32);
        }
        if let Some(region) = pending.input_region {
            self.input_region = region;
        }
        if let Some(source) = pending.source {
            self.viewport.source = source;
        }
        if let Some(destination) = pending.destination {
            self.viewport.destination = destination;
        }
        let mut committed = Committed {
            damage: Vec::new(),
            is_unmapped: false,
            is_resized: false,
            is_rescaled_in_place: false,
            callbacks: pending.callbacks,
        };
        match pending.buffer {
            Some(Some(buffer)) => {
                if let Some(shm) = buffer.data::<ShmBuffer>() {
                    let is_new = !self.has_content
                        || self.canvas.width() != shm.width
                        || self.canvas.height() != shm.height;
                    self.canvas.resize(shm.width, shm.height);
                    self.mapping = Mapping::new((shm.width, shm.height), self.scale, self.viewport);
                    let bounds = self.canvas.bounds();
                    let mapping = self.mapping;
                    let mut rects: Vec<Rect> = if is_new {
                        vec![bounds]
                    } else {
                        pending
                            .buffer_damage
                            .iter()
                            .copied()
                            .chain(
                                pending
                                    .surface_damage
                                    .iter()
                                    .map(|rect| mapping.to_buffer(*rect)),
                            )
                            .filter_map(|rect| rect.intersect(&bounds))
                            .collect()
                    };
                    let canvas = &mut self.canvas;
                    // A frame still queued or compressing holds these pixels: copying the
                    // rectangles copies the whole canvas first.
                    let is_shared = !rects.is_empty() && canvas.is_shared();
                    if is_shared {
                        SHARED_COPIES.fetch_add(1, Ordering::Relaxed);
                    }
                    let copy_started = crate::timing::is_on().then(crate::timing::now_us);
                    let copied = shm.pool.read(|bytes| {
                        let Some(bytes) = bytes.get(shm.offset..) else {
                            return;
                        };
                        let source = Source {
                            bytes,
                            stride: shm.stride,
                            alpha: shm.alpha,
                        };
                        for rect in &rects {
                            canvas.copy_from(&source, *rect);
                        }
                    });
                    if copied.is_none() {
                        rects.clear();
                    }
                    if let Some(started) = copy_started {
                        let area: i64 = rects.iter().map(Rect::area).sum();
                        crate::timing::line(format_args!(
                            "commit copy_us={} area={area} size={}x{} shared={} shared_total={}",
                            crate::timing::now_us().saturating_sub(started),
                            shm.width,
                            shm.height,
                            u8::from(is_shared),
                            SHARED_COPIES.load(Ordering::Relaxed),
                        ));
                    }
                    self.has_content = true;
                    committed.damage = rects;
                }
                buffer.release();
            }
            Some(None) => {
                committed.is_unmapped = self.has_content;
                self.has_content = false;
                self.canvas.resize(0, 0);
                self.mapping = Mapping::default();
            }
            None if self.has_content => {
                // A new crop, size or scale applies to the buffer the surface has.
                let size = (self.canvas.width(), self.canvas.height());
                self.mapping = Mapping::new(size, self.scale, self.viewport);
            }
            None => {}
        }
        self.drawn_scale = self.mapping.scale(told);
        let size = self.size();
        committed.is_resized = old_size != size;
        committed.is_rescaled_in_place = had_content
            && self.has_content
            && (old_size.0, old_size.1) == (size.0, size.1)
            && old_size.3 != size.3;
        committed
    }

    /// What a resize changes: the buffer, how it lands on the surface and its scale.
    fn size(&self) -> (i32, i32, Mapping, Scale) {
        (
            self.canvas.width(),
            self.canvas.height(),
            self.mapping,
            self.drawn_scale,
        )
    }
}
