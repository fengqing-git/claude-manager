//! Buffer pixels per logical pixel, in 120ths as `wp_fractional_scale_v1` counts them (150 is
//! 125 %), and what a scale makes of logical lengths: sizes round up, positions down.

use cm_desktop_wire::{MAX_SCALE, SCALE_DENOMINATOR, whole_scale};

use crate::geometry::clamp_i32;

const DENOMINATOR: i64 = SCALE_DENOMINATOR as i64;
/// `wl_fixed` and viewport sources count in 256ths of a pixel.
pub(crate) const FIXED_ONE: i64 = 256;

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub(crate) struct Scale(u32);

impl Scale {
    pub const ONE: Self = Self(SCALE_DENOMINATOR);
    pub const MAX: Self = Self(MAX_SCALE * SCALE_DENOMINATOR);

    /// Clamped to the scales the wire carries.
    pub fn from_120(scale_120: u32) -> Self {
        Self(scale_120.clamp(Self::ONE.0, Self::MAX.0))
    }

    pub fn whole(scale: u32) -> Self {
        Self::from_120(scale.saturating_mul(SCALE_DENOMINATOR))
    }

    pub fn get_120(self) -> u32 {
        self.0
    }

    /// The next whole scale up: what apps that know only whole scales render at.
    pub fn whole_up(self) -> u32 {
        whole_scale(self.0)
    }

    /// `logical` pixels in buffer pixels, rounded up: the room a buffer needs.
    pub fn ceil(self, logical: i32) -> i32 {
        clamp_i32(div_ceil(
            i64::from(logical) * i64::from(self.0),
            DENOMINATOR,
        ))
    }

    /// `logical` pixels in buffer pixels, rounded down: where a position lands.
    pub fn floor(self, logical: i32) -> i32 {
        clamp_i32((i64::from(logical) * i64::from(self.0)).div_euclid(DENOMINATOR))
    }

    /// `logical` pixels in buffer pixels, to the nearest.
    pub fn round(self, logical: i32) -> i32 {
        let doubled = 2 * i64::from(logical) * i64::from(self.0) + DENOMINATOR;
        clamp_i32(doubled.div_euclid(2 * DENOMINATOR))
    }

    /// The scale of a buffer whose shown part is `shown` (256ths of a buffer pixel) on a surface
    /// of `logical` pixels. A client draws a scale it was told as `ceil(logical × scale)` pixels,
    /// cropped to `logical × scale` or not, so a scale of `told` counts when both sides come
    /// within a pixel of it: the closest such, the newest of equals, since a surface of a few
    /// pixels comes within a pixel of more than one. Anything else is the nearest 120th of the
    /// longer side.
    pub fn of_buffer(shown: (i64, i64), logical: (i32, i32), told: &[Scale]) -> Self {
        let (width, height) = (i64::from(logical.0), i64::from(logical.1));
        if width <= 0 || height <= 0 || shown.0 <= 0 || shown.1 <= 0 {
            return Self::ONE;
        }
        // |shown / 256 − logical × scale / 120|, in 256ths of 120ths of a pixel.
        let miss = |scale: Scale, shown: i64, logical: i64| {
            (shown * DENOMINATOR - logical * i64::from(scale.0) * FIXED_ONE).abs()
        };
        let pixel = FIXED_ONE * DENOMINATOR;
        let closest = told
            .iter()
            .filter_map(|scale| {
                let (across, down) = (miss(*scale, shown.0, width), miss(*scale, shown.1, height));
                (across <= pixel && down <= pixel).then_some((across + down, *scale))
            })
            .min_by_key(|(miss, _)| *miss);
        if let Some((_, scale)) = closest {
            return scale;
        }
        let (shown, logical) = if width >= height {
            (shown.0, width)
        } else {
            (shown.1, height)
        };
        let nearest = (2 * shown * DENOMINATOR + logical * FIXED_ONE) / (2 * logical * FIXED_ONE);
        Self::from_120(u32::try_from(nearest).unwrap_or(u32::MAX))
    }
}

/// `1.25`; a whole scale without decimals.
impl std::fmt::Display for Scale {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let (whole, rest) = (self.0 / SCALE_DENOMINATOR, self.0 % SCALE_DENOMINATOR);
        if rest == 0 {
            return write!(formatter, "{whole}");
        }
        let hundredths = (rest * 100 + SCALE_DENOMINATOR / 2) / SCALE_DENOMINATOR;
        let decimals = format!("{hundredths:02}");
        write!(formatter, "{whole}.{}", decimals.trim_end_matches('0'))
    }
}

/// The scales clients were told lately, newest first, and the highest ever told: a buffer
/// drawn at a recent one still counts as drawn at it while clients catch up with a change, and
/// a frame above the highest is one this computer never asked for.
#[derive(Debug, Clone)]
pub(crate) struct Told {
    recent: Vec<Scale>,
    highest: u32,
}

impl Told {
    /// The current scale and the one before it, each exact and whole.
    const KEPT: usize = 4;

    pub fn new() -> Self {
        Self {
            recent: Vec::new(),
            highest: 1,
        }
    }

    /// `scale` is told now: exactly when `is_fractional`, and as its whole scale either way.
    pub fn tell(&mut self, scale: Scale, is_fractional: bool) {
        let whole = Scale::whole(scale.whole_up());
        let exact = is_fractional.then_some(scale);
        for told in [Some(whole), exact].into_iter().flatten() {
            self.recent.retain(|other| *other != told);
            self.recent.insert(0, told);
        }
        self.recent.truncate(Self::KEPT);
        self.highest = self.highest.max(whole.whole_up());
    }

    pub fn recent(&self) -> &[Scale] {
        &self.recent
    }

    /// The highest scale a frame may have.
    pub fn highest(&self) -> Scale {
        Scale::whole(self.highest)
    }
}

/// Where a surface's buffer lands in its window's frame, in buffer pixels: the surface's corner
/// is `offset` logical pixels from the window's (rounded down), and its crop leaves out
/// `origin` buffer pixels on the left and top.
pub(crate) fn place(offset: (i32, i32), origin: (i32, i32), scale: Scale) -> (i32, i32) {
    (
        scale.floor(offset.0).saturating_sub(origin.0),
        scale.floor(offset.1).saturating_sub(origin.1),
    )
}

fn div_ceil(value: i64, divisor: i64) -> i64 {
    -(-value).div_euclid(divisor)
}

#[cfg(test)]
mod tests {
    use super::*;

    const S125: Scale = Scale(150);

    #[test]
    fn sizes_round_up_positions_down() {
        assert_eq!(S125.ceil(1001), 1252);
        assert_eq!(S125.floor(1001), 1251);
        assert_eq!(S125.round(1001), 1251);
        assert_eq!(S125.round(1002), 1253);
        assert_eq!(S125.ceil(2048), 2560);
        assert_eq!(S125.floor(-3), -4);
        assert_eq!(S125.ceil(-3), -3);
        assert_eq!(Scale(180).ceil(1001), 1502);
        assert_eq!(Scale(210).ceil(10), 18);
    }

    #[test]
    fn whole_scales_multiply_exactly() {
        for whole in 1..=4 {
            let scale = Scale::whole(whole);
            for logical in [-7, 0, 1, 13, 1001, 2048] {
                let exact = logical * whole as i32;
                assert_eq!(scale.ceil(logical), exact);
                assert_eq!(scale.floor(logical), exact);
                assert_eq!(scale.round(logical), exact);
            }
            assert_eq!(scale.whole_up(), whole);
        }
    }

    #[test]
    fn clamps_to_what_the_wire_carries() {
        assert_eq!(Scale::from_120(0), Scale::ONE);
        assert_eq!(Scale::from_120(10_000), Scale::MAX);
        assert_eq!(Scale::whole(9), Scale::MAX);
        assert_eq!(S125.whole_up(), 2);
        assert_eq!(Scale(121).whole_up(), 2);
    }

    #[test]
    fn reads_as_a_decimal() {
        let shown: Vec<String> = [120, 150, 180, 210, 240, 140, 121]
            .map(|scale_120| Scale(scale_120).to_string())
            .into();
        assert_eq!(shown, ["1", "1.25", "1.5", "1.75", "2", "1.17", "1.01"]);
    }

    #[test]
    fn remembers_the_newest_scales_exact_first_and_the_highest() {
        let mut told = Told::new();
        told.tell(S125, true);
        assert_eq!(told.recent(), [S125, Scale::whole(2)]);
        told.tell(Scale(180), true);
        assert_eq!(
            told.recent(),
            [Scale(180), Scale::whole(2), S125],
            "the whole scale is told once"
        );
        told.tell(Scale::ONE, true);
        told.tell(Scale(210), true);
        assert_eq!(
            told.recent(),
            [Scale(210), Scale::whole(2), Scale::ONE, Scale(180)]
        );
        assert_eq!(told.highest(), Scale::whole(2));
        told.tell(Scale(300), true);
        told.tell(Scale::ONE, true);
        assert_eq!(told.highest(), Scale::whole(3), "the highest stays");
    }

    #[test]
    fn whole_scales_alone_are_told_without_fractional_scales() {
        let mut told = Told::new();
        told.tell(Scale::whole(2), false);
        assert_eq!(told.recent(), [Scale::whole(2)]);
        told.tell(S125, false);
        assert_eq!(told.recent(), [Scale::whole(2)]);
        assert_eq!(told.highest(), Scale::whole(2));
    }

    #[test]
    fn places_a_surface_by_its_rounded_down_corner_less_its_crop() {
        assert_eq!(place((37, 38), (0, 0), S125), (46, 47));
        assert_eq!(place((-10, 0), (0, 0), S125), (-13, 0));
        assert_eq!(place((4, 8), (2, 3), S125), (3, 7));
        assert_eq!(place((3, 5), (0, 0), Scale::whole(2)), (6, 10));
    }

    #[test]
    fn a_buffer_drawn_at_a_told_scale_has_that_scale() {
        let px = |pixels: i64| pixels * FIXED_ONE;
        // Rounded up and not cropped, cropped exactly, or exact.
        assert_eq!(
            Scale::of_buffer((px(1252), px(877)), (1001, 701), &[S125]),
            S125
        );
        assert_eq!(
            Scale::of_buffer((1251 * 256 + 64, 876 * 256 + 64), (1001, 701), &[S125]),
            S125
        );
        assert_eq!(
            Scale::of_buffer((px(2560), px(1550)), (2048, 1240), &[S125]),
            S125
        );
        // A small popup, where the nearest 120th of its size would be off.
        assert_eq!(Scale::of_buffer((px(47), px(14)), (37, 11), &[S125]), S125);
        // Still at the scale before the last change.
        assert_eq!(
            Scale::of_buffer((px(1252), px(877)), (1001, 701), &[Scale(180), S125]),
            S125
        );
        assert_eq!(
            Scale::of_buffer((px(1502), px(1052)), (1001, 701), &[Scale(180), S125]),
            Scale(180)
        );
    }

    #[test]
    fn a_surface_of_a_few_pixels_takes_the_told_scale_it_fits_best() {
        let px = |pixels: i64| pixels * FIXED_ONE;
        // 125 % to 150 %: 4×4 logical pixels are 5×5 at 1.25 and 6×6 at 1.5, a pixel apart.
        let told = [Scale(180), Scale::whole(2), S125];
        assert_eq!(Scale::of_buffer((px(5), px(5)), (4, 4), &told), S125);
        assert_eq!(Scale::of_buffer((px(6), px(6)), (4, 4), &told), Scale(180));
        // 3 at 1.25 rounds up to 4, half a pixel from 1.5's 4.5: still 1.25.
        assert_eq!(Scale::of_buffer((px(4), px(4)), (3, 3), &told), S125);
        // As close to both: the newest.
        assert_eq!(
            Scale::of_buffer((px(11), px(11)), (8, 8), &[Scale(180), S125]),
            Scale(180)
        );
    }

    #[test]
    fn a_buffer_at_a_scale_nobody_told_gets_the_nearest_120th() {
        let px = |pixels: i64| pixels * FIXED_ONE;
        assert_eq!(
            Scale::of_buffer((px(2000), px(1000)), (1000, 500), &[S125]),
            Scale::whole(2)
        );
        assert_eq!(
            Scale::of_buffer((px(1750), px(700)), (1000, 400), &[]),
            Scale(210)
        );
        assert_eq!(
            Scale::of_buffer((px(500), px(500)), (1000, 1000), &[]),
            Scale::ONE,
            "below one is clamped"
        );
        assert_eq!(
            Scale::of_buffer((px(10), px(10)), (0, 0), &[S125]),
            Scale::ONE
        );
    }
}
