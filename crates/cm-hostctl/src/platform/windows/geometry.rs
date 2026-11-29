//! Whole-pixel rectangles, the unit GDI and SendInput work in.

use windows::Win32::Foundation::RECT;

use crate::platform::Rect;

/// Left and top inclusive, right and bottom exclusive, like a Win32 `RECT`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) struct PixelRect {
    pub(super) left: i32,
    pub(super) top: i32,
    pub(super) right: i32,
    pub(super) bottom: i32,
}

impl PixelRect {
    /// The smallest pixel rectangle covering `rect`.
    pub(super) fn enclosing(rect: Rect) -> Self {
        Self {
            left: clamp_to_i32(rect.x.floor()),
            top: clamp_to_i32(rect.y.floor()),
            right: clamp_to_i32((rect.x + rect.width).ceil()),
            bottom: clamp_to_i32((rect.y + rect.height).ceil()),
        }
    }

    pub(super) fn width(&self) -> i32 {
        (self.right - self.left).max(0)
    }

    pub(super) fn height(&self) -> i32 {
        (self.bottom - self.top).max(0)
    }

    pub(super) fn is_empty(&self) -> bool {
        self.width() == 0 || self.height() == 0
    }

    pub(super) fn intersect(&self, other: Self) -> Option<Self> {
        let overlap = Self {
            left: self.left.max(other.left),
            top: self.top.max(other.top),
            right: self.right.min(other.right),
            bottom: self.bottom.min(other.bottom),
        };
        (!overlap.is_empty()).then_some(overlap)
    }

    /// The same rectangle measured from `origin` instead of the screen's origin.
    pub(super) fn relative_to(&self, origin: Self) -> Self {
        Self {
            left: self.left - origin.left,
            top: self.top - origin.top,
            right: self.right - origin.left,
            bottom: self.bottom - origin.top,
        }
    }

    pub(super) fn to_rect(self) -> Rect {
        Rect {
            x: self.left.into(),
            y: self.top.into(),
            width: self.width().into(),
            height: self.height().into(),
        }
    }
}

impl From<RECT> for PixelRect {
    fn from(rect: RECT) -> Self {
        Self {
            left: rect.left,
            top: rect.top,
            right: rect.right,
            bottom: rect.bottom,
        }
    }
}

fn clamp_to_i32(value: f64) -> i32 {
    // `as` saturates and maps NaN to 0, which is what an out-of-range coordinate deserves.
    value as i32
}

#[cfg(test)]
mod tests {
    use super::*;

    fn pixels(left: i32, top: i32, right: i32, bottom: i32) -> PixelRect {
        PixelRect {
            left,
            top,
            right,
            bottom,
        }
    }

    #[test]
    fn encloses_fractional_rectangles_outward() {
        let rect = Rect {
            x: -10.5,
            y: 3.2,
            width: 20.0,
            height: 0.5,
        };
        assert_eq!(PixelRect::enclosing(rect), pixels(-11, 3, 10, 4));
    }

    #[test]
    fn intersects_or_reports_no_overlap() {
        let screen = pixels(-1920, 0, 1920, 1080);
        assert_eq!(
            pixels(1800, 1000, 2000, 1200).intersect(screen),
            Some(pixels(1800, 1000, 1920, 1080))
        );
        assert_eq!(pixels(1920, 0, 2000, 10).intersect(screen), None);
    }

    #[test]
    fn measures_from_another_origin() {
        let window = pixels(100, 50, 400, 300);
        assert_eq!(
            pixels(108, 50, 392, 292).relative_to(window),
            pixels(8, 0, 292, 242)
        );
        assert_eq!(
            window.to_rect(),
            Rect {
                x: 100.0,
                y: 50.0,
                width: 300.0,
                height: 250.0
            }
        );
    }
}
