//! The account colours as the app's avatar paints them (`ui/tokens.css`, light appearance), so
//! the badge on the Dock or taskbar icon matches the avatar beside the account's name.

use cm_model::Color;

use super::canvas::Paint;

/// `--hue-*` in the light appearance.
fn hue(color: Color) -> [u8; 3] {
    match color {
        Color::Blue => [0x1f, 0x7c, 0xf2],
        Color::Purple => [0x8a, 0x55, 0xd6],
        Color::Pink => [0xe0, 0x50, 0x8f],
        Color::Orange => [0xe9, 0x82, 0x1c],
        Color::Yellow => [0xc9, 0x9a, 0x06],
        Color::Green => [0x2a, 0xa8, 0x4a],
        Color::Teal => [0x1a, 0x9f, 0xa8],
        Color::Graphite => [0x6b, 0x72, 0x80],
    }
}

/// The avatar's fill, `color-mix(in srgb, hue 88%, black)`: a shade under the hue so the white
/// initial reads on yellow and orange too.
pub(super) fn badge_fill(color: Color) -> Paint {
    let [red, green, blue] = hue(color).map(|channel| f32::from(channel) / 255.0 * 0.88);
    Paint::opaque(red, green, blue)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn mixes_each_hue_with_black_like_the_avatar() {
        let blue = badge_fill(Color::Blue).to_rgba8();
        assert_eq!(blue, [27, 109, 213, 255]);
        for color in Color::ALL {
            let [red, green, blue, alpha] = badge_fill(color).to_rgba8();
            assert_eq!(alpha, 255);
            assert!(
                red.max(green).max(blue) < 225,
                "{color:?} stays a shade under white"
            );
        }
    }
}
