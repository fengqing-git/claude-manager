//! Positions along a drag path.

use crate::platform::Point;

/// The point `fraction` (0..=1) of the way along the polyline `path`, by length.
pub(super) fn point_along(path: &[Point], fraction: f64) -> Point {
    let Some(&last) = path.last() else {
        return Point { x: 0.0, y: 0.0 };
    };
    let total: f64 = path.windows(2).map(|pair| distance(pair[0], pair[1])).sum();
    if total <= f64::EPSILON {
        return last;
    }
    let mut remaining = fraction.clamp(0.0, 1.0) * total;
    for pair in path.windows(2) {
        let length = distance(pair[0], pair[1]);
        if remaining <= length && length > 0.0 {
            let share = remaining / length;
            return Point {
                x: pair[0].x + (pair[1].x - pair[0].x) * share,
                y: pair[0].y + (pair[1].y - pair[0].y) * share,
            };
        }
        remaining -= length;
    }
    last
}

fn distance(from: Point, to: Point) -> f64 {
    (to.x - from.x).hypot(to.y - from.y)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn point(x: f64, y: f64) -> Point {
        Point { x, y }
    }

    #[test]
    fn walks_segments_by_length() {
        let path = [point(0.0, 0.0), point(100.0, 0.0), point(100.0, 300.0)];
        assert_eq!(point_along(&path, 0.0), point(0.0, 0.0));
        assert_eq!(point_along(&path, 0.25), point(100.0, 0.0));
        assert_eq!(point_along(&path, 0.5), point(100.0, 100.0));
        assert_eq!(point_along(&path, 1.0), point(100.0, 300.0));
        assert_eq!(point_along(&path, 7.0), point(100.0, 300.0));
    }

    #[test]
    fn handles_degenerate_paths() {
        assert_eq!(
            point_along(&[point(5.0, 5.0), point(5.0, 5.0)], 0.5),
            point(5.0, 5.0)
        );
        assert_eq!(point_along(&[point(1.0, 2.0)], 0.5), point(1.0, 2.0));
    }
}
