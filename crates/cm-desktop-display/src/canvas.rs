//! A surface's last pixels (BGRA, premultiplied), copied out of the client's buffer so the
//! buffer can go straight back, and the window pixels made from them.

use std::sync::Arc;

use cm_desktop_wire::MAX_BUFFER_SIDE;

use crate::geometry::Rect;

const PIXEL: usize = 4;

/// Cloning shares the pixels: a frame being compressed on other threads holds clones, and a
/// commit that comes meanwhile copies them first, so that frame keeps what it was given.
#[derive(Debug, Default, Clone)]
pub(crate) struct Canvas {
    width: i32,
    height: i32,
    data: Arc<Vec<u8>>,
}

/// How a client buffer stores its pixels.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Alpha {
    /// `argb8888`: premultiplied alpha, as Wayland defines it.
    Premultiplied,
    /// `xrgb8888`: the fourth byte is padding.
    Opaque,
}

/// Where a client buffer's pixels are in its pool.
#[derive(Debug, Clone, Copy)]
pub(crate) struct Source<'a> {
    pub bytes: &'a [u8],
    pub stride: usize,
    pub alpha: Alpha,
}

impl Canvas {
    pub fn width(&self) -> i32 {
        self.width
    }

    pub fn height(&self) -> i32 {
        self.height
    }

    pub fn bounds(&self) -> Rect {
        Rect::from_size(self.width, self.height)
    }

    /// Changes the size, clearing the pixels when it differs.
    pub fn resize(&mut self, width: i32, height: i32) {
        if width == self.width && height == self.height {
            return;
        }
        self.width = width.max(0);
        self.height = height.max(0);
        self.data = Arc::new(vec![0; self.width as usize * self.height as usize * PIXEL]);
    }

    /// Copies `rect` (clipped to both sizes) from a buffer of the canvas's size.
    pub fn copy_from(&mut self, source: &Source<'_>, rect: Rect) {
        let Some(rect) = rect.intersect(&self.bounds()) else {
            return;
        };
        let row_len = rect.width as usize * PIXEL;
        let stride = self.width as usize * PIXEL;
        let data = Arc::make_mut(&mut self.data);
        for row in 0..rect.height as usize {
            let y = rect.y as usize + row;
            let from = y * source.stride + rect.x as usize * PIXEL;
            let Some(pixels) = source.bytes.get(from..from + row_len) else {
                return;
            };
            let to = y * stride + rect.x as usize * PIXEL;
            let target = &mut data[to..to + row_len];
            target.copy_from_slice(pixels);
            if source.alpha == Alpha::Opaque {
                for pixel in target.as_chunks_mut::<PIXEL>().0 {
                    pixel[3] = 0xFF;
                }
            }
        }
    }

    /// Whether a clone (a frame waiting or being compressed) still holds these pixels.
    pub fn is_shared(&self) -> bool {
        Arc::strong_count(&self.data) > 1
    }

    fn row(&self, y: i32, x: i32, width: i32) -> &[u8] {
        let from = (y as usize * self.width as usize + x as usize) * PIXEL;
        &self.data[from..from + width as usize * PIXEL]
    }
}

/// A canvas placed in a window, its top-left corner at `x`, `y` buffer pixels; only its
/// `shown` part (canvas pixels) is drawn.
#[derive(Debug, Clone, Copy)]
pub(crate) struct Layer<'a> {
    pub canvas: &'a Canvas,
    pub x: i32,
    pub y: i32,
    pub shown: Rect,
}

impl<'a> Layer<'a> {
    /// The whole canvas.
    #[cfg(test)]
    pub fn new(canvas: &'a Canvas, x: i32, y: i32) -> Self {
        Self::cropped(canvas, x, y, canvas.bounds())
    }

    pub fn cropped(canvas: &'a Canvas, x: i32, y: i32, shown: Rect) -> Self {
        Self {
            canvas,
            x,
            y,
            shown,
        }
    }

    /// The window pixels it draws.
    fn placed(&self) -> Option<Rect> {
        self.shown
            .intersect(&self.canvas.bounds())
            .map(|shown| shown.translate(self.x, self.y))
    }
}

/// A layer that holds (shares) its canvas's pixels, for drawing on another thread.
#[derive(Debug, Clone)]
pub(crate) struct Shared {
    canvas: Canvas,
    x: i32,
    y: i32,
    shown: Rect,
}

impl Shared {
    pub fn layer(&self) -> Layer<'_> {
        Layer::cropped(&self.canvas, self.x, self.y, self.shown)
    }
}

impl From<&Layer<'_>> for Shared {
    fn from(layer: &Layer<'_>) -> Self {
        Self {
            canvas: layer.canvas.clone(),
            x: layer.x,
            y: layer.y,
            shown: layer.shown,
        }
    }
}

/// The packed rows of `rect` (window buffer pixels) with `layers` drawn bottom to top;
/// uncovered pixels are transparent. Straight from the canvas when one layer alone covers
/// `rect` with whole rows of its own; otherwise made in `scratch`, which keeps its size so the
/// next frame neither allocates nor clears it again.
pub(crate) fn view<'s>(rect: Rect, layers: &[Layer<'s>], scratch: &'s mut Vec<u8>) -> &'s [u8] {
    if rect.is_empty() {
        return &[];
    }
    let row_len = rect.width as usize * PIXEL;
    let len = row_len * rect.height as usize;
    let visible = |layer: &Layer<'_>| layer.placed()?.intersect(&rect);
    let mut drawn = layers
        .iter()
        .filter_map(|layer| Some((layer, visible(layer)?)));
    let bottom = drawn.next();
    let is_alone = drawn.next().is_none();
    let covers = bottom.is_some_and(|(_, area)| area == rect);
    if let Some((layer, _)) = bottom.filter(|_| covers && is_alone) {
        // One layer over transparency is that layer's pixels.
        let canvas: &'s Canvas = layer.canvas;
        let (x, y) = (rect.x - layer.x, rect.y - layer.y);
        if x == 0 && rect.width == canvas.width {
            let from = y as usize * row_len;
            return &canvas.data[from..from + len];
        }
        let out = sized(scratch, len);
        for (row, target) in out.chunks_exact_mut(row_len).enumerate() {
            target.copy_from_slice(canvas.row(y + row as i32, x, rect.width));
        }
        return out;
    }
    let out = sized(scratch, len);
    if !covers {
        out.fill(0);
    }
    // The lowest layer drawn lands on transparency (or on stale pixels it covers), where
    // blending equals copying.
    let mut is_lowest = true;
    for layer in layers {
        let Some(area) = visible(layer) else {
            continue;
        };
        for y in area.y..area.y + area.height {
            let source = layer.canvas.row(y - layer.y, area.x - layer.x, area.width);
            let from = (y - rect.y) as usize * row_len + (area.x - rect.x) as usize * PIXEL;
            let target = &mut out[from..from + area.width as usize * PIXEL];
            if is_lowest {
                target.copy_from_slice(source);
            } else {
                blend_over(target, source);
            }
        }
        is_lowest = false;
    }
    out
}

fn sized(scratch: &mut Vec<u8>, len: usize) -> &mut [u8] {
    if scratch.len() < len {
        scratch.resize(len, 0);
    }
    &mut scratch[..len]
}

/// What `view` must match: every layer drawn in order over a cleared rectangle.
#[cfg(test)]
pub(crate) fn compose(rect: Rect, layers: &[Layer<'_>], out: &mut Vec<u8>) {
    out.clear();
    if rect.is_empty() {
        return;
    }
    let row_len = rect.width as usize * PIXEL;
    out.resize(row_len * rect.height as usize, 0);
    for (index, layer) in layers.iter().enumerate() {
        let Some(visible) = layer.placed().and_then(|placed| placed.intersect(&rect)) else {
            continue;
        };
        let blend = index > 0;
        for y in visible.y..visible.y + visible.height {
            let source = layer
                .canvas
                .row(y - layer.y, visible.x - layer.x, visible.width);
            let from = (y - rect.y) as usize * row_len + (visible.x - rect.x) as usize * PIXEL;
            let target = &mut out[from..from + visible.width as usize * PIXEL];
            if blend {
                blend_over(target, source);
            } else {
                target.copy_from_slice(source);
            }
        }
    }
}

/// Premultiplied source-over.
fn blend_over(target: &mut [u8], source: &[u8]) {
    let targets = target.as_chunks_mut::<PIXEL>().0.iter_mut();
    for (target, source) in targets.zip(source.as_chunks::<PIXEL>().0) {
        let alpha = u32::from(source[3]);
        if alpha == 0xFF {
            target.copy_from_slice(source);
            continue;
        }
        if alpha == 0 && source[..3] == [0, 0, 0] {
            continue;
        }
        let keep = 255 - alpha;
        for channel in 0..PIXEL {
            let under = (u32::from(target[channel]) * keep + 127) / 255;
            target[channel] = (u32::from(source[channel]) + under).min(255) as u8;
        }
    }
}

/// The offset and stride of a buffer that fits its pool.
pub(crate) fn check_buffer(
    pool_size: usize,
    offset: i32,
    width: i32,
    height: i32,
    stride: i32,
) -> Option<(usize, usize)> {
    let max = i32::try_from(MAX_BUFFER_SIDE).ok()?;
    if width <= 0 || height <= 0 || width > max || height > max {
        return None;
    }
    let offset = usize::try_from(offset).ok()?;
    let stride = usize::try_from(stride).ok()?;
    let row = width as usize * 4;
    if stride < row {
        return None;
    }
    let end = offset.checked_add(stride.checked_mul(height as usize - 1)?.checked_add(row)?)?;
    (end <= pool_size).then_some((offset, stride))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn filled(width: i32, height: i32, pixel: [u8; 4]) -> Canvas {
        let mut canvas = Canvas::default();
        canvas.resize(width, height);
        let bytes: Vec<u8> = pixel.repeat(width as usize * height as usize);
        canvas.copy_from(
            &Source {
                bytes: &bytes,
                stride: width as usize * 4,
                alpha: Alpha::Premultiplied,
            },
            canvas.bounds(),
        );
        canvas
    }

    #[test]
    fn copies_a_rectangle_and_forces_alpha_for_opaque_buffers() {
        let mut canvas = Canvas::default();
        canvas.resize(4, 4);
        let bytes = vec![7u8; 4 * 4 * 4];
        canvas.copy_from(
            &Source {
                bytes: &bytes,
                stride: 16,
                alpha: Alpha::Opaque,
            },
            Rect::new(1, 1, 2, 2),
        );
        let mut out = Vec::new();
        compose(
            Rect::from_size(4, 4),
            &[Layer::new(&canvas, 0, 0)],
            &mut out,
        );
        assert_eq!(&out[0..4], &[0, 0, 0, 0]);
        let inside = (4 + 1) * 4;
        assert_eq!(&out[inside..inside + 4], &[7, 7, 7, 0xFF]);
    }

    #[test]
    fn crops_to_the_requested_rectangle() {
        let canvas = filled(10, 10, [1, 2, 3, 255]);
        let mut out = Vec::new();
        compose(
            Rect::new(8, 8, 4, 4),
            &[Layer::new(&canvas, 0, 0)],
            &mut out,
        );
        assert_eq!(out.len(), 4 * 4 * 4);
        assert_eq!(&out[0..4], &[1, 2, 3, 255]);
        assert_eq!(&out[2 * 4..3 * 4], &[0, 0, 0, 0]);
    }

    #[test]
    fn blends_upper_layers_over_lower_ones() {
        let bottom = filled(2, 2, [0, 0, 200, 255]);
        let top = filled(1, 1, [100, 0, 0, 128]);
        let mut out = Vec::new();
        compose(
            Rect::from_size(2, 2),
            &[Layer::new(&bottom, 0, 0), Layer::new(&top, 1, 1)],
            &mut out,
        );
        assert_eq!(&out[12..16], &[100, 0, 100, 255]);
        assert_eq!(&out[0..4], &[0, 0, 200, 255]);
    }

    #[test]
    fn draws_only_the_shown_part_of_a_cropped_layer() {
        let bottom = filled(6, 6, [0, 0, 200, 255]);
        let top = filled(4, 4, [100, 0, 0, 255]);
        // The top's pixels 1..3 land on the window's 2..4.
        let layers = [
            Layer::new(&bottom, 0, 0),
            Layer::cropped(&top, 1, 1, Rect::new(1, 1, 2, 2)),
        ];
        let mut out = Vec::new();
        compose(Rect::from_size(6, 6), &layers, &mut out);
        let pixel = |x: usize, y: usize| &out[(y * 6 + x) * 4..(y * 6 + x) * 4 + 4];
        assert_eq!(pixel(1, 1), &[0, 0, 200, 255], "cropped away");
        assert_eq!(pixel(2, 2), &[100, 0, 0, 255]);
        assert_eq!(pixel(3, 3), &[100, 0, 0, 255]);
        assert_eq!(pixel(4, 4), &[0, 0, 200, 255], "cropped away");
        same_as_compose(Rect::from_size(6, 6), &layers);
        same_as_compose(Rect::new(2, 2, 2, 2), &layers[1..]);
        same_as_compose(Rect::new(1, 2, 3, 1), &layers[1..]);
    }

    /// A canvas of pseudo-random premultiplied pixels with alphas from 0 to 255, opaque,
    /// translucent and clear ones all present.
    fn speckled(width: i32, height: i32, seed: u32) -> Canvas {
        let mut state = seed | 1;
        let mut bytes = Vec::with_capacity(width as usize * height as usize * 4);
        for _ in 0..width * height {
            state ^= state << 13;
            state ^= state >> 17;
            state ^= state << 5;
            let alpha = match state % 4 {
                0 => 0,
                1 => 255,
                _ => (state >> 8) as u8,
            };
            // Mostly valid premultiplied pixels, and some a client should not send.
            let channel = |shift: u32| {
                let raw = (state >> shift) as u8;
                if state.is_multiple_of(7) {
                    raw
                } else {
                    raw.min(alpha)
                }
            };
            bytes.extend([channel(10), channel(16), channel(24), alpha]);
        }
        let mut canvas = Canvas::default();
        canvas.resize(width, height);
        canvas.copy_from(
            &Source {
                bytes: &bytes,
                stride: width as usize * 4,
                alpha: Alpha::Premultiplied,
            },
            canvas.bounds(),
        );
        canvas
    }

    fn same_as_compose(rect: Rect, layers: &[Layer<'_>]) {
        let mut expected = Vec::new();
        compose(rect, layers, &mut expected);
        // Stale bytes from an earlier frame must never show through.
        let mut scratch = vec![0xA5; expected.len() + 64];
        assert_eq!(view(rect, layers, &mut scratch), &expected[..], "{rect:?}");
        let mut empty = Vec::new();
        assert_eq!(view(rect, layers, &mut empty), &expected[..], "{rect:?}");
    }

    #[test]
    fn a_single_layer_is_shown_as_its_own_rows() {
        let window = speckled(40, 30, 1);
        let layers = [Layer::new(&window, 0, 0)];
        // Whole rows come straight from the canvas.
        let mut scratch = Vec::new();
        let band = view(Rect::new(0, 10, 40, 5), &layers, &mut scratch);
        assert_eq!(band, &window.data[10 * 40 * 4..15 * 40 * 4]);
        assert!(scratch.is_empty());
        for rect in [
            Rect::new(0, 0, 40, 30),
            Rect::new(0, 29, 40, 1),
            Rect::new(3, 4, 20, 9),
            Rect::new(39, 0, 1, 30),
        ] {
            same_as_compose(rect, &layers);
        }
    }

    #[test]
    fn a_window_inside_its_shadow_matches_the_composed_pixels() {
        // The window's geometry starts 10 pixels into the buffer, as Claude's does.
        let window = speckled(44, 34, 2);
        let layers = [Layer::new(&window, -10, -10)];
        for rect in [
            Rect::new(0, 0, 24, 14),
            Rect::new(0, 5, 24, 3),
            Rect::new(20, 0, 14, 24),
            // Past the buffer: transparent there.
            Rect::new(30, 20, 10, 10),
        ] {
            same_as_compose(rect, &layers);
        }
    }

    #[test]
    fn several_layers_match_the_composed_pixels() {
        let bottom = speckled(30, 30, 3);
        let middle = speckled(12, 8, 4);
        let top = speckled(5, 40, 5);
        let stacks: [Vec<Layer<'_>>; 4] = [
            vec![
                Layer::new(&bottom, 0, 0),
                Layer::new(&middle, 4, 6),
                Layer::new(&top, 20, -5),
            ],
            // The lowest layer covers only part of the window.
            vec![Layer::new(&middle, 2, 2), Layer::new(&top, 6, 0)],
            // A subsurface below the main surface.
            vec![Layer::new(&top, 1, 1), Layer::new(&bottom, 0, 0)],
            Vec::new(),
        ];
        for layers in &stacks {
            for y in [0, 3, 7, 25] {
                for (x, width, height) in [(0, 30, 5), (5, 10, 10), (0, 30, 30), (25, 10, 2)] {
                    same_as_compose(Rect::new(x, y, width, height), layers);
                }
            }
        }
    }

    #[test]
    fn an_upper_layer_alone_in_a_band_is_still_its_own_pixels() {
        let bottom = speckled(20, 10, 6);
        let popup = speckled(20, 10, 7);
        let layers = [Layer::new(&bottom, 0, 0), Layer::new(&popup, 0, 10)];
        same_as_compose(Rect::new(0, 10, 20, 10), &layers);
        same_as_compose(Rect::new(0, 5, 20, 10), &layers);
    }

    #[test]
    fn a_clone_keeps_its_pixels_when_the_canvas_is_committed_again() {
        let mut canvas = speckled(8, 8, 8);
        let held = canvas.clone();
        let before = held.data.to_vec();
        canvas.copy_from(
            &Source {
                bytes: &[1; 8 * 8 * 4],
                stride: 8 * 4,
                alpha: Alpha::Premultiplied,
            },
            canvas.bounds(),
        );
        assert_eq!(*held.data, before);
        assert!(canvas.data.iter().all(|byte| *byte == 1));
        // Once nothing else holds them, a commit writes in place.
        drop(held);
        let at = Arc::as_ptr(&canvas.data);
        canvas.copy_from(
            &Source {
                bytes: &[2; 8 * 8 * 4],
                stride: 8 * 4,
                alpha: Alpha::Premultiplied,
            },
            Rect::new(0, 0, 1, 1),
        );
        assert_eq!(Arc::as_ptr(&canvas.data), at);
    }

    #[test]
    fn ignores_a_source_shorter_than_it_claims() {
        let mut canvas = Canvas::default();
        canvas.resize(4, 4);
        canvas.copy_from(
            &Source {
                bytes: &[9u8; 20],
                stride: 16,
                alpha: Alpha::Premultiplied,
            },
            canvas.bounds(),
        );
        assert_eq!(canvas.row(0, 0, 1), &[9, 9, 9, 9]);
        assert_eq!(canvas.row(3, 0, 1), &[0, 0, 0, 0]);
    }

    #[test]
    fn accepts_a_buffer_that_fits() {
        assert_eq!(check_buffer(400, 0, 10, 10, 40), Some((0, 40)));
        assert_eq!(check_buffer(400, 40, 10, 9, 40), Some((40, 40)));
    }

    #[test]
    fn refuses_buffers_outside_the_pool() {
        assert_eq!(check_buffer(399, 0, 10, 10, 40), None);
        assert_eq!(check_buffer(400, 0, 10, 10, 39), None);
        assert_eq!(check_buffer(400, -1, 10, 10, 40), None);
        assert_eq!(check_buffer(usize::MAX, 0, 20_000, 10, 80_000), None);
    }
}
