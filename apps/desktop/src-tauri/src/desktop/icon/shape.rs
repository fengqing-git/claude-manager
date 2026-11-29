//! Signed distances for the few shapes the icon is made of, so every edge is anti-aliased
//! analytically at any size.

/// How much larger a superellipse corner's radius is than the circular radius it replaces, so
/// both cut a square's diagonal at the same point: `(1 - 2^-½) / (1 - 2^-¼)`.
const CONTINUOUS_RADIUS_SCALE: f64 = 1.840_9;
/// Exponent of the corner curve: above 2 its curvature fades to zero where it meets the
/// straight side, which is what makes macOS icon corners look continuous.
const CORNER_EXPONENT: i32 = 4;

/// A rounded square with continuous corners, the outline of macOS app icons and of the app's
/// avatars.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(super) struct Squircle {
    center_x: f64,
    center_y: f64,
    half: f64,
    /// The corner curve's radius: the circular radius times `CONTINUOUS_RADIUS_SCALE`.
    corner: f64,
}

impl Squircle {
    /// A square at `left`, `top` with sides `side`, whose corners match a circular radius of
    /// `radius_share` × `side`.
    pub(super) fn new(left: f64, top: f64, side: f64, radius_share: f64) -> Self {
        let half = side / 2.0;
        Self {
            center_x: left + half,
            center_y: top + half,
            half,
            corner: (side * radius_share * CONTINUOUS_RADIUS_SCALE).clamp(0.0, half),
        }
    }

    pub(super) fn left(&self) -> f64 {
        self.center_x - self.half
    }

    pub(super) fn top(&self) -> f64 {
        self.center_y - self.half
    }

    pub(super) fn side(&self) -> f64 {
        self.half * 2.0
    }

    /// The same shape `by` pixels larger on every side, its corners rounder by as much, so a
    /// ring between the two keeps one width all around.
    pub(super) fn grown(&self, by: f64) -> Self {
        let half = (self.half + by).max(0.0);
        Self {
            half,
            corner: (self.corner + by).clamp(0.0, half),
            ..*self
        }
    }

    pub(super) fn shifted(&self, x: f64, y: f64) -> Self {
        Self {
            center_x: self.center_x + x,
            center_y: self.center_y + y,
            ..*self
        }
    }

    /// Signed distance in pixels from the outline: negative inside. Exact on the sides,
    /// first-order along the corner curve, which is plenty for a one-pixel edge.
    pub(super) fn distance(&self, x: f64, y: f64) -> f64 {
        let along_x = (x - self.center_x).abs();
        let along_y = (y - self.center_y).abs();
        let straight = self.half - self.corner;
        if along_x <= straight || along_y <= straight || self.corner <= 0.0 {
            return along_x.max(along_y) - self.half;
        }
        let u = (along_x - straight) / self.corner;
        let v = (along_y - straight) / self.corner;
        let norm = (u.powi(CORNER_EXPONENT) + v.powi(CORNER_EXPONENT)).powf(0.25);
        if norm < 1e-9 {
            return -self.corner;
        }
        let gradient = (u.powi(6) + v.powi(6)).sqrt() / norm.powi(3);
        (norm - 1.0) * self.corner / gradient.max(1e-9)
    }

    /// How much of the pixel whose centre is at `x`, `y` the shape covers.
    pub(super) fn coverage(&self, x: f64, y: f64) -> f32 {
        edge_coverage(self.distance(x, y))
    }
}

/// A rounded rectangle with circular corners: the glyph's window.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(super) struct RoundedRect {
    pub(super) center_x: f64,
    pub(super) center_y: f64,
    pub(super) half_width: f64,
    pub(super) half_height: f64,
    pub(super) radius: f64,
}

impl RoundedRect {
    pub(super) fn distance(&self, x: f64, y: f64) -> f64 {
        let radius = self.radius.min(self.half_width).min(self.half_height);
        let along_x = (x - self.center_x).abs() - (self.half_width - radius);
        let along_y = (y - self.center_y).abs() - (self.half_height - radius);
        let outside = along_x.max(0.0).hypot(along_y.max(0.0));
        outside + along_x.max(along_y).min(0.0) - radius
    }
}

/// Coverage of a pixel whose centre lies `distance` pixels outside an edge.
pub(super) fn edge_coverage(distance: f64) -> f32 {
    (0.5 - distance).clamp(0.0, 1.0) as f32
}

/// Coverage of a band `width` pixels wide centred on an outline: a stroke.
pub(super) fn stroke_coverage(distance: f64, width: f64) -> f32 {
    edge_coverage(distance.abs() - width / 2.0)
}

/// A shape blurred by a Gaussian of `sigma` pixels, seen `distance` pixels from its outline:
/// close to a real blur for shapes much rounder than `sigma`, at no buffer cost.
pub(super) fn blurred_coverage(distance: f64, sigma: f64) -> f32 {
    if sigma <= 0.0 {
        return edge_coverage(distance);
    }
    (0.5 * (1.0 - error_function(distance / (sigma * std::f64::consts::SQRT_2)))) as f32
}

/// Abramowitz and Stegun 7.1.26, within 1.5e-7.
fn error_function(value: f64) -> f64 {
    let sign = value.signum();
    let value = value.abs();
    let t = 1.0 / (1.0 + 0.327_591_1 * value);
    let polynomial = t
        * (0.254_829_592
            + t * (-0.284_496_736
                + t * (1.421_413_741 + t * (-1.453_152_027 + t * 1.061_405_429))));
    sign * (1.0 - polynomial * (-value * value).exp())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn squircle_distance_is_exact_on_the_sides() {
        let square = Squircle::new(10.0, 10.0, 100.0, 0.225);
        assert!((square.distance(60.0, 10.0)).abs() < 1e-9);
        assert!((square.distance(60.0, 5.0) - 5.0).abs() < 1e-9);
        assert!((square.distance(60.0, 60.0) + 50.0).abs() < 1e-9);
    }

    #[test]
    fn squircle_corner_cuts_the_diagonal_where_a_circular_corner_would() {
        let side = 200.0;
        let radius = 0.225 * side;
        let square = Squircle::new(0.0, 0.0, side, 0.225);
        // A circular corner of `radius` meets the diagonal this far in from the corner.
        let inset = radius * (1.0 - std::f64::consts::FRAC_1_SQRT_2);
        assert!(square.distance(inset, inset).abs() < 0.5);
        assert!(square.coverage(0.5, 0.5) == 0.0, "the corner is cut");
        assert!(square.coverage(inset + 3.0, inset + 3.0) == 1.0);
    }

    #[test]
    fn grown_squircle_keeps_its_ring_even() {
        let square = Squircle::new(0.0, 0.0, 100.0, 0.28);
        let ring = square.grown(4.0);
        for (x, y) in [(50.0, -4.0), (-4.0, 50.0), (104.0, 50.0)] {
            assert!(
                ring.distance(x, y).abs() < 1e-6,
                "({x}, {y}) is on the grown edge"
            );
        }
    }

    #[test]
    fn rounded_rect_distance_matches_its_outline() {
        let rect = RoundedRect {
            center_x: 0.0,
            center_y: 0.0,
            half_width: 20.0,
            half_height: 10.0,
            radius: 4.0,
        };
        assert!(rect.distance(20.0, 0.0).abs() < 1e-9);
        assert!((rect.distance(0.0, 12.0) - 2.0).abs() < 1e-9);
        let corner = 4.0 * (1.0 - std::f64::consts::FRAC_1_SQRT_2);
        assert!(rect.distance(20.0 - corner, 10.0 - corner).abs() < 1e-9);
    }

    #[test]
    fn blur_is_half_on_the_outline_and_fades_both_ways() {
        assert!((blurred_coverage(0.0, 3.0) - 0.5).abs() < 1e-6);
        assert!(blurred_coverage(-9.0, 3.0) > 0.99);
        assert!(blurred_coverage(9.0, 3.0) < 0.01);
        assert_eq!(stroke_coverage(0.0, 2.0), 1.0);
        assert_eq!(stroke_coverage(3.0, 2.0), 0.0);
    }
}
