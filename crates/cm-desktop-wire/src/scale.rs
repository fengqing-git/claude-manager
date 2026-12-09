//! Scales between whole numbers, counted in 120ths as `wp_fractional_scale_v1` counts them:
//! 150 is 125 %. A message that carries one (`scale_120`) also carries its whole scale, the next
//! one up, which is all that peers from before fractional scales read.

use crate::MAX_SCALE;

/// One whole scale, in 120ths.
pub const SCALE_DENOMINATOR: u32 = 120;

/// The whole scale that goes with `scale_120`: the one apps that know only whole scales render
/// at.
pub fn whole_scale(scale_120: u32) -> u32 {
    scale_120.div_ceil(SCALE_DENOMINATOR)
}

/// Whether `scale` is a whole scale Linux renders at and `scale_120`, when given, a scale of
/// that range whose whole scale is `scale`.
pub(crate) fn is_valid_scale(scale: u32, scale_120: Option<u32>) -> bool {
    (1..=MAX_SCALE).contains(&scale)
        && scale_120.is_none_or(|scale_120| {
            (SCALE_DENOMINATOR..=MAX_SCALE * SCALE_DENOMINATOR).contains(&scale_120)
                && whole_scale(scale_120) == scale
        })
}

#[cfg(test)]
#[path = "scale_tests.rs"]
mod tests;
