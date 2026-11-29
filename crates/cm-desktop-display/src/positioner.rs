//! Where an `xdg_popup` goes: the `xdg_positioner` rules, kept inside the toplevel because the
//! app draws popups in their toplevel's window.

use crate::geometry::Rect;

const SLIDE_X: u32 = 1;
const SLIDE_Y: u32 = 2;
const FLIP_X: u32 = 4;
const FLIP_Y: u32 = 8;
const RESIZE_X: u32 = 16;
const RESIZE_Y: u32 = 32;

/// One axis of an anchor or gravity: towards the start (left, top), the middle, or the end.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub(crate) enum Side {
    Start,
    #[default]
    Middle,
    End,
}

impl Side {
    fn flipped(self) -> Self {
        match self {
            Self::Start => Self::End,
            Self::Middle => Self::Middle,
            Self::End => Self::Start,
        }
    }
}

/// The horizontal and vertical side of an `xdg_positioner` anchor or gravity value (they share
/// one numbering: none, top, bottom, left, right, top_left, bottom_left, top_right,
/// bottom_right).
pub(crate) fn sides(value: u32) -> (Side, Side) {
    use Side::{End, Middle, Start};
    match value {
        1 => (Middle, Start),
        2 => (Middle, End),
        3 => (Start, Middle),
        4 => (End, Middle),
        5 => (Start, Start),
        6 => (Start, End),
        7 => (End, Start),
        8 => (End, End),
        _ => (Middle, Middle),
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub(crate) struct Placement {
    pub width: i32,
    pub height: i32,
    /// Relative to the parent's window geometry.
    pub anchor_rect: Rect,
    pub anchor: (Side, Side),
    pub gravity: (Side, Side),
    pub adjustment: u32,
    pub offset: (i32, i32),
}

impl Placement {
    /// The popup's window geometry relative to its parent's, kept inside `bounds` (also
    /// relative to the parent) by the adjustments the client allows, and by sliding when they
    /// are not enough.
    pub fn place(&self, bounds: &Rect) -> Rect {
        let unconstrained = self.unconstrained(false, false);
        let mut x = self.constrain_axis(Axis::X, unconstrained, bounds);
        let mut y = self.constrain_axis(Axis::Y, unconstrained, bounds);
        if !fits(Axis::X, &Rect::new(x.0, 0, x.1, 1), bounds) {
            x.0 = slide(x.0, x.1, bounds.x, bounds.width);
        }
        if !fits(Axis::Y, &Rect::new(0, y.0, 1, y.1), bounds) {
            y.0 = slide(y.0, y.1, bounds.y, bounds.height);
        }
        Rect::new(x.0, y.0, x.1, y.1)
    }

    fn unconstrained(&self, flip_x: bool, flip_y: bool) -> Rect {
        let anchor = (
            flip_if(self.anchor.0, flip_x),
            flip_if(self.anchor.1, flip_y),
        );
        let gravity = (
            flip_if(self.gravity.0, flip_x),
            flip_if(self.gravity.1, flip_y),
        );
        let offset_x = if flip_x {
            -self.offset.0
        } else {
            self.offset.0
        };
        let offset_y = if flip_y {
            -self.offset.1
        } else {
            self.offset.1
        };
        let rect = &self.anchor_rect;
        let point_x = along(rect.x, rect.width, anchor.0);
        let point_y = along(rect.y, rect.height, anchor.1);
        let x = before(point_x, self.width, gravity.0).saturating_add(offset_x);
        let y = before(point_y, self.height, gravity.1).saturating_add(offset_y);
        Rect::new(x, y, self.width, self.height)
    }

    /// (start, length) on one axis after flipping, sliding and resizing as allowed.
    fn constrain_axis(&self, axis: Axis, rect: Rect, bounds: &Rect) -> (i32, i32) {
        let (flip, slide_bit, resize) = match axis {
            Axis::X => (FLIP_X, SLIDE_X, RESIZE_X),
            Axis::Y => (FLIP_Y, SLIDE_Y, RESIZE_Y),
        };
        let mut rect = rect;
        if !fits(axis, &rect, bounds) && self.adjustment & flip != 0 {
            let flipped = self.unconstrained(axis == Axis::X, axis == Axis::Y);
            if fits(axis, &flipped, bounds) {
                rect = flipped;
            }
        }
        let (mut start, mut length, bounds_start, bounds_length) = match axis {
            Axis::X => (rect.x, rect.width, bounds.x, bounds.width),
            Axis::Y => (rect.y, rect.height, bounds.y, bounds.height),
        };
        if !fits_span(start, length, bounds_start, bounds_length)
            && self.adjustment & slide_bit != 0
        {
            start = slide(start, length, bounds_start, bounds_length);
        }
        if !fits_span(start, length, bounds_start, bounds_length) && self.adjustment & resize != 0 {
            let end = (i64::from(start) + i64::from(length))
                .min(i64::from(bounds_start) + i64::from(bounds_length));
            let new_start = start.max(bounds_start);
            if end > i64::from(new_start) {
                length = (end - i64::from(new_start)) as i32;
                start = new_start;
            }
        }
        (start, length)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Axis {
    X,
    Y,
}

fn flip_if(side: Side, flip: bool) -> Side {
    if flip { side.flipped() } else { side }
}

fn along(start: i32, length: i32, side: Side) -> i32 {
    match side {
        Side::Start => start,
        Side::Middle => start.saturating_add(length / 2),
        Side::End => start.saturating_add(length),
    }
}

/// Where a span of `length` starts so it lies on `side` of `point`.
fn before(point: i32, length: i32, side: Side) -> i32 {
    match side {
        Side::Start => point.saturating_sub(length),
        Side::Middle => point.saturating_sub(length / 2),
        Side::End => point,
    }
}

fn fits(axis: Axis, rect: &Rect, bounds: &Rect) -> bool {
    match axis {
        Axis::X => fits_span(rect.x, rect.width, bounds.x, bounds.width),
        Axis::Y => fits_span(rect.y, rect.height, bounds.y, bounds.height),
    }
}

fn fits_span(start: i32, length: i32, bounds_start: i32, bounds_length: i32) -> bool {
    start >= bounds_start
        && i64::from(start) + i64::from(length)
            <= i64::from(bounds_start) + i64::from(bounds_length)
}

/// Moves a span back inside; one longer than the bounds starts at their start.
fn slide(start: i32, length: i32, bounds_start: i32, bounds_length: i32) -> i32 {
    let bounds_end = i64::from(bounds_start) + i64::from(bounds_length);
    let mut start = i64::from(start);
    if start + i64::from(length) > bounds_end {
        start = bounds_end - i64::from(length);
    }
    if start < i64::from(bounds_start) {
        start = i64::from(bounds_start);
    }
    crate::geometry::clamp_i32(start)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn menu(anchor_rect: Rect, adjustment: u32) -> Placement {
        Placement {
            width: 100,
            height: 200,
            anchor_rect,
            anchor: sides(6),
            gravity: sides(8),
            adjustment,
            offset: (0, 0),
        }
    }

    #[test]
    fn places_below_the_anchor() {
        let placement = menu(Rect::new(10, 10, 50, 20), 0);
        assert_eq!(
            placement.place(&Rect::from_size(800, 600)),
            Rect::new(10, 30, 100, 200)
        );
    }

    #[test]
    fn flips_above_when_there_is_no_room_below() {
        let placement = menu(Rect::new(10, 500, 50, 20), FLIP_Y);
        assert_eq!(
            placement.place(&Rect::from_size(800, 600)),
            Rect::new(10, 300, 100, 200)
        );
    }

    #[test]
    fn slides_back_inside_on_the_right() {
        let placement = menu(Rect::new(750, 10, 50, 20), SLIDE_X);
        assert_eq!(
            placement.place(&Rect::from_size(800, 600)),
            Rect::new(700, 30, 100, 200)
        );
    }

    #[test]
    fn resizes_when_allowed_and_nothing_else_helps() {
        let placement = menu(Rect::new(10, 10, 50, 20), RESIZE_Y);
        assert_eq!(
            placement.place(&Rect::from_size(800, 100)),
            Rect::new(10, 30, 100, 70)
        );
    }

    #[test]
    fn slides_anyway_when_the_client_allows_nothing() {
        let placement = menu(Rect::new(750, 10, 50, 20), 0);
        assert_eq!(placement.place(&Rect::from_size(800, 600)).x, 700);
    }

    #[test]
    fn centres_with_no_anchor_or_gravity() {
        let placement = Placement {
            width: 20,
            height: 10,
            anchor_rect: Rect::new(0, 0, 100, 100),
            ..Placement::default()
        };
        assert_eq!(
            placement.place(&Rect::from_size(800, 600)),
            Rect::new(40, 45, 20, 10)
        );
    }

    #[test]
    fn keeps_a_submenu_inside_the_toplevel_seen_from_its_parent() {
        // The parent menu sits at 700, 0 in a 800-wide toplevel: bounds as seen from it.
        let submenu = Placement {
            width: 150,
            height: 50,
            anchor_rect: Rect::new(0, 40, 100, 20),
            anchor: sides(7),
            gravity: sides(8),
            adjustment: FLIP_X | SLIDE_Y,
            offset: (0, 0),
        };
        let placed = submenu.place(&Rect::new(-700, 0, 800, 600));
        assert_eq!(placed, Rect::new(-150, 40, 150, 50));
    }
}
