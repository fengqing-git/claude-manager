//! What part of a surface's buffer it shows and at what size: its buffer scale
//! (`wl_surface.set_buffer_scale`) or its `wp_viewport` crop (`set_source`) and size
//! (`set_destination`). Clients that render at a fractional scale draw `ceil(logical × scale)`
//! pixels, crop them to `logical × scale` and show them on `logical` pixels.

use crate::geometry::{Rect, clamp_i32};
use crate::scale::{FIXED_ONE, Scale};

/// A rectangle in 256ths of a pixel (`wl_fixed`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub(crate) struct Fixed {
    pub x: i64,
    pub y: i64,
    pub width: i64,
    pub height: i64,
}

/// The double-buffered `wp_viewport` state.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub(crate) struct Viewport {
    /// In the buffer's pixels divided by its buffer scale.
    pub source: Option<Fixed>,
    /// Logical pixels.
    pub destination: Option<(i32, i32)>,
}

impl Viewport {
    pub fn is_set(&self) -> bool {
        self.source.is_some() || self.destination.is_some()
    }
}

/// How a committed buffer lands on its surface.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub(crate) struct Mapping {
    /// The surface's size in logical pixels.
    pub logical: (i32, i32),
    /// The part of the buffer shown, in 256ths of a buffer pixel.
    pub shown: Fixed,
    /// A buffer scale alone: exactly that many buffer pixels per logical pixel.
    whole: Option<i32>,
    buffer: (i32, i32),
}

impl Mapping {
    /// For a buffer of `buffer` pixels. A source reaching outside the buffer is cut to it, and
    /// a size the source alone gives is rounded: the protocol makes both errors that end the
    /// client, which a pixel of rounding is not worth here.
    pub fn new(buffer: (i32, i32), buffer_scale: i32, viewport: Viewport) -> Self {
        let buffer_scale = buffer_scale.max(1);
        if !viewport.is_set() {
            let logical = (buffer.0 / buffer_scale, buffer.1 / buffer_scale);
            let side = |logical: i32| i64::from(logical) * i64::from(buffer_scale) * FIXED_ONE;
            return Self {
                logical,
                shown: Fixed {
                    x: 0,
                    y: 0,
                    width: side(logical.0),
                    height: side(logical.1),
                },
                whole: Some(buffer_scale),
                buffer,
            };
        }
        let whole = Fixed {
            x: 0,
            y: 0,
            width: i64::from(buffer.0.max(0)) * FIXED_ONE,
            height: i64::from(buffer.1.max(0)) * FIXED_ONE,
        };
        let scaled = |value: i64| value * i64::from(buffer_scale);
        let shown = viewport.source.map_or(whole, |source| {
            let x = scaled(source.x).clamp(0, whole.width);
            let y = scaled(source.y).clamp(0, whole.height);
            Fixed {
                x,
                y,
                width: scaled(source.width).min(whole.width - x),
                height: scaled(source.height).min(whole.height - y),
            }
        });
        let logical = viewport.destination.unwrap_or_else(|| {
            let side = |shown: i64| {
                clamp_i32((shown + FIXED_ONE / 2) / FIXED_ONE / i64::from(buffer_scale))
            };
            match viewport.source {
                Some(_) => (side(shown.width), side(shown.height)),
                None => (buffer.0 / buffer_scale, buffer.1 / buffer_scale),
            }
        });
        Self {
            logical,
            shown,
            whole: None,
            buffer,
        }
    }

    /// Buffer pixels per logical pixel; `told` are the scales clients were told lately.
    pub fn scale(&self, told: &[Scale]) -> Scale {
        match self.whole {
            Some(whole) => Scale::whole(u32::try_from(whole).unwrap_or(1)),
            None => Scale::of_buffer((self.shown.width, self.shown.height), self.logical, told),
        }
    }

    /// The buffer pixels drawn: the whole buffer under a buffer scale alone, as ever, or the
    /// pixels the crop touches.
    pub fn shown_pixels(&self) -> Rect {
        if self.whole.is_some() {
            return Rect::from_size(self.buffer.0, self.buffer.1);
        }
        let (left, top) = self.origin();
        let right = clamp_i32(-(-(self.shown.x + self.shown.width)).div_euclid(FIXED_ONE));
        let bottom = clamp_i32(-(-(self.shown.y + self.shown.height)).div_euclid(FIXED_ONE));
        Rect::new(
            left,
            top,
            clamp_i32(i64::from(right) - i64::from(left)),
            clamp_i32(i64::from(bottom) - i64::from(top)),
        )
    }

    /// The buffer pixel at the surface's top-left corner.
    pub fn origin(&self) -> (i32, i32) {
        (
            clamp_i32(self.shown.x.div_euclid(FIXED_ONE)),
            clamp_i32(self.shown.y.div_euclid(FIXED_ONE)),
        )
    }

    /// The buffer pixels a rectangle of the surface's logical pixels touches.
    pub fn to_buffer(self, rect: Rect) -> Rect {
        if let Some(whole) = self.whole {
            return rect.scale(whole);
        }
        let (left, right) = axis(
            rect.x,
            rect.right(),
            self.shown.x,
            self.shown.width,
            self.logical.0,
        );
        let (top, bottom) = axis(
            rect.y,
            rect.bottom(),
            self.shown.y,
            self.shown.height,
            self.logical.1,
        );
        Rect::new(
            left,
            top,
            clamp_i32(i64::from(right) - i64::from(left)),
            clamp_i32(i64::from(bottom) - i64::from(top)),
        )
    }
}

/// The first and past-the-last buffer pixels of logical `start..end` on an axis where
/// `logical` pixels show `shown_len` 256ths of a pixel from `shown_start`.
fn axis(start: i32, end: i64, shown_start: i64, shown_len: i64, logical: i32) -> (i32, i32) {
    if logical <= 0 {
        return (0, 0);
    }
    let logical = i64::from(logical);
    let per = logical * FIXED_ONE;
    let at = |position: i64| shown_start * logical + position * shown_len;
    let first = at(i64::from(start)).div_euclid(per);
    let past = -(-at(end)).div_euclid(per);
    (clamp_i32(first), clamp_i32(past))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn fixed(x: f64, y: f64, width: f64, height: f64) -> Fixed {
        let raw = |value: f64| (value * FIXED_ONE as f64).round() as i64;
        Fixed {
            x: raw(x),
            y: raw(y),
            width: raw(width),
            height: raw(height),
        }
    }

    fn told() -> [Scale; 1] {
        [Scale::from_120(150)]
    }

    #[test]
    fn a_buffer_scale_alone_multiplies_exactly() {
        let mapping = Mapping::new((2441, 1641), 2, Viewport::default());
        assert_eq!(mapping.logical, (1220, 820));
        assert_eq!(mapping.scale(&told()), Scale::whole(2));
        assert_eq!(mapping.origin(), (0, 0));
        assert_eq!(
            mapping.to_buffer(Rect::new(3, 5, 7, 9)),
            Rect::new(6, 10, 14, 18)
        );
        let one = Mapping::new((100, 50), 1, Viewport::default());
        assert_eq!(one.scale(&[]), Scale::ONE);
        assert_eq!(one.to_buffer(Rect::new(1, 2, 3, 4)), Rect::new(1, 2, 3, 4));
    }

    #[test]
    fn a_destination_sets_the_logical_size_of_a_fractional_buffer() {
        let viewport = Viewport {
            source: None,
            destination: Some((2048, 1240)),
        };
        let mapping = Mapping::new((2560, 1550), 1, viewport);
        assert_eq!(mapping.logical, (2048, 1240));
        assert_eq!(mapping.scale(&told()), Scale::from_120(150));
        // Logical damage covers the buffer pixels it touches.
        assert_eq!(
            mapping.to_buffer(Rect::new(1, 1, 2, 2)),
            Rect::new(1, 1, 3, 3)
        );
        assert_eq!(
            mapping.to_buffer(Rect::new(0, 0, 2048, 1240)),
            Rect::new(0, 0, 2560, 1550)
        );
    }

    #[test]
    fn a_root_surface_cropped_to_its_exact_size_keeps_the_told_scale() {
        // Chromium: 1001 × 701 at 1.25 draws 1252 × 877 and shows 1251.25 × 876.25 of it.
        let viewport = Viewport {
            source: Some(fixed(0.0, 0.0, 1251.25, 876.25)),
            destination: Some((1001, 701)),
        };
        let mapping = Mapping::new((1252, 877), 1, viewport);
        assert_eq!(mapping.logical, (1001, 701));
        assert_eq!(mapping.scale(&told()), Scale::from_120(150));
        assert_eq!(mapping.origin(), (0, 0));
        assert_eq!(
            mapping.to_buffer(Rect::new(0, 0, 1001, 701)),
            Rect::new(0, 0, 1252, 877)
        );
        assert_eq!(
            mapping.to_buffer(Rect::new(1000, 700, 1, 1)),
            Rect::new(1250, 875, 2, 2)
        );
    }

    #[test]
    fn a_new_scale_follows_the_buffer_through_a_change() {
        let at = |buffer: (i32, i32), logical: (i32, i32), told: &[Scale]| {
            let viewport = Viewport {
                source: None,
                destination: Some(logical),
            };
            Mapping::new(buffer, 1, viewport).scale(told)
        };
        let (s125, s150, s200) = (
            Scale::from_120(150),
            Scale::from_120(180),
            Scale::from_120(240),
        );
        // A window of 1001 × 701 from 1.25 to 1.5: until the app draws again, its old buffer
        // still counts as drawn at 1.25.
        assert_eq!(at((1252, 877), (1001, 701), &[s150, s200, s125]), s125);
        assert_eq!(at((1502, 1052), (1001, 701), &[s150, s200, s125]), s150);
        // Maximized on a screen of 2000 × 1250 pixels, from 1.25 to 2: the same buffer.
        assert_eq!(at((2000, 1250), (1600, 1000), &[s125, s200]), s125);
        assert_eq!(at((2000, 1250), (1000, 625), &[s200, s125]), s200);
    }

    #[test]
    fn draws_the_buffer_pixels_its_crop_touches() {
        let whole = Mapping::new((2441, 1641), 2, Viewport::default());
        assert_eq!(
            whole.shown_pixels(),
            Rect::new(0, 0, 2441, 1641),
            "as before"
        );
        let viewport = Viewport {
            source: Some(fixed(0.0, 0.0, 1251.25, 876.25)),
            destination: Some((1001, 701)),
        };
        let root = Mapping::new((1252, 877), 1, viewport);
        assert_eq!(root.shown_pixels(), Rect::new(0, 0, 1252, 877));
        let viewport = Viewport {
            source: Some(fixed(10.5, 20.0, 30.0, 40.25)),
            destination: Some((24, 32)),
        };
        let inner = Mapping::new((100, 100), 1, viewport);
        assert_eq!(inner.shown_pixels(), Rect::new(10, 20, 31, 41));
        assert_eq!(inner.origin(), (10, 20));
    }

    #[test]
    fn a_source_alone_crops_and_sets_the_size() {
        let viewport = Viewport {
            source: Some(fixed(50.0, 40.0, 100.0, 60.0)),
            destination: None,
        };
        let mapping = Mapping::new((200, 200), 1, viewport);
        assert_eq!(mapping.logical, (100, 60));
        assert_eq!(mapping.origin(), (50, 40));
        assert_eq!(mapping.scale(&told()), Scale::ONE);
        assert_eq!(
            mapping.to_buffer(Rect::new(0, 0, 10, 10)),
            Rect::new(50, 40, 10, 10)
        );
    }

    #[test]
    fn a_source_counts_in_pixels_after_the_buffer_scale() {
        let viewport = Viewport {
            source: Some(fixed(25.0, 25.0, 50.0, 50.0)),
            destination: None,
        };
        let mapping = Mapping::new((400, 400), 2, viewport);
        assert_eq!(mapping.logical, (50, 50));
        assert_eq!(mapping.origin(), (50, 50));
        assert_eq!(mapping.scale(&[]), Scale::whole(2));
    }

    #[test]
    fn a_source_outside_the_buffer_is_cut_to_it() {
        let viewport = Viewport {
            source: Some(fixed(90.0, -1.0, 50.0, 50.0)),
            destination: Some((10, 10)),
        };
        let mapping = Mapping::new((100, 100), 1, viewport);
        assert_eq!(mapping.shown, fixed(90.0, 0.0, 10.0, 50.0));
        assert_eq!(mapping.logical, (10, 10));
    }

    #[test]
    fn an_empty_surface_maps_nothing() {
        let viewport = Viewport {
            source: None,
            destination: Some((0, 0)),
        };
        let mapping = Mapping::new((0, 0), 1, viewport);
        assert_eq!(mapping.scale(&told()), Scale::ONE);
        assert!(mapping.to_buffer(Rect::new(0, 0, 5, 5)).is_empty());
    }
}
