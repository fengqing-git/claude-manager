//! Screen pixels to SendInput's absolute coordinates.

/// Largest absolute coordinate SendInput accepts.
const ABSOLUTE_MAX: i32 = 65_535;

/// Maps a coordinate of the virtual screen (`origin` and `extent` along one axis) to the
/// 0..=65535 range of MOUSEEVENTF_ABSOLUTE | MOUSEEVENTF_VIRTUALDESK. Aims at the centre
/// of the target pixel, so Windows' truncating conversion back lands on that pixel.
pub(super) fn normalize(value: f64, origin: i32, extent: i32) -> i32 {
    if extent <= 1 {
        return 0;
    }
    let extent = f64::from(extent);
    let pixel = (value - f64::from(origin)).floor().clamp(0.0, extent - 1.0);
    let absolute = ((pixel + 0.5) * 65_536.0 / extent).floor();
    (absolute as i32).clamp(0, ABSOLUTE_MAX)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// How Windows turns an absolute coordinate back into a pixel.
    fn to_pixel(absolute: i32, extent: i32) -> i32 {
        ((i64::from(absolute) * i64::from(extent)) >> 16) as i32
    }

    #[test]
    fn every_pixel_round_trips_on_common_screen_sizes() {
        for extent in [2, 7, 768, 1080, 1366, 1920, 2160, 2560, 3840, 5120, 7680] {
            for pixel in 0..extent {
                let absolute = normalize(f64::from(pixel) + 0.7, 0, extent);
                assert!((0..=ABSOLUTE_MAX).contains(&absolute));
                assert_eq!(to_pixel(absolute, extent), pixel, "extent {extent}");
            }
        }
    }

    #[test]
    fn measures_from_a_negative_origin_and_clamps_to_the_screen() {
        // A monitor left of the main one: the virtual screen starts at -1920.
        assert_eq!(to_pixel(normalize(-1920.0, -1920, 3840), 3840), 0);
        assert_eq!(to_pixel(normalize(0.0, -1920, 3840), 3840), 1920);
        assert_eq!(to_pixel(normalize(5000.0, -1920, 3840), 3840), 3839);
        assert_eq!(
            normalize(-5000.0, -1920, 3840),
            normalize(-1920.0, -1920, 3840)
        );
        assert_eq!(normalize(10.0, 0, 1), 0);
    }
}
