//! A frame's scale: buffer pixels per logical pixel, exact in 120ths as `cm_desktop_wire` counts
//! them (150 is 125 %). A frame without an exact scale has its whole one.

use std::fmt;

use cm_desktop_wire::SCALE_DENOMINATOR;
use serde::{Serialize, Serializer};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) struct Scale(u32);

impl Scale {
    /// A frame's scale: `scale_120` when Linux sent it, otherwise the whole `scale`.
    pub(super) fn of_frame(scale: u32, scale_120: Option<u32>) -> Self {
        Self(scale_120.unwrap_or_else(|| scale.saturating_mul(SCALE_DENOMINATOR)))
    }

    /// The buffer pixels `logical` pixels take, rounded up as Linux rounds them.
    pub(super) fn buffer_side(self, logical: u32) -> u64 {
        (u64::from(logical) * u64::from(self.0)).div_ceil(u64::from(SCALE_DENOMINATOR))
    }
}

/// `2`, `1.25`, `1.17`: at most two decimals, for the log.
impl fmt::Display for Scale {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        let denominator = u64::from(SCALE_DENOMINATOR);
        let hundredths = (u64::from(self.0) * 100 + denominator / 2) / denominator;
        let (whole, rest) = (hundredths / 100, hundredths % 100);
        match rest {
            0 => write!(formatter, "{whole}"),
            _ if rest.is_multiple_of(10) => write!(formatter, "{whole}.{}", rest / 10),
            _ => write!(formatter, "{whole}.{rest:02}"),
        }
    }
}

/// The page's number: a whole scale as the integer it always was, any other exactly.
impl Serialize for Scale {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        if self.0.is_multiple_of(SCALE_DENOMINATOR) {
            serializer.serialize_u32(self.0 / SCALE_DENOMINATOR)
        } else {
            serializer.serialize_f64(f64::from(self.0) / f64::from(SCALE_DENOMINATOR))
        }
    }
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    #[test]
    fn writes_at_most_two_decimals_and_whole_scales_without_any() {
        for (scale_120, written) in [
            (120, "1"),
            (140, "1.17"),
            (150, "1.25"),
            (180, "1.5"),
            (210, "1.75"),
            (240, "2"),
            (300, "2.5"),
            (480, "4"),
        ] {
            assert_eq!(Scale(scale_120).to_string(), written);
        }
        assert_eq!(Scale::of_frame(3, None).to_string(), "3");
    }

    #[test]
    fn hands_the_page_whole_scales_as_integers_and_others_exactly() {
        let number = |scale: Scale| serde_json::to_value(scale).unwrap();
        assert_eq!(number(Scale::of_frame(2, None)), json!(2));
        assert_eq!(number(Scale::of_frame(2, Some(240))), json!(2));
        assert_eq!(number(Scale::of_frame(2, Some(150))), json!(1.25));
        assert_eq!(number(Scale::of_frame(2, Some(210))), json!(1.75));
        assert_eq!(number(Scale::of_frame(2, Some(140))), json!(140.0 / 120.0));
        assert_eq!(serde_json::to_string(&Scale(180)).unwrap(), "1.5");
    }

    #[test]
    fn rounds_buffer_sides_up() {
        assert_eq!(Scale::of_frame(2, Some(150)).buffer_side(2049), 2562);
        assert_eq!(Scale::of_frame(2, Some(150)).buffer_side(2048), 2560);
        assert_eq!(Scale::of_frame(2, None).buffer_side(2049), 4098);
        assert_eq!(
            Scale::of_frame(4, None).buffer_side(u32::MAX),
            u64::from(u32::MAX) * 4
        );
    }
}
