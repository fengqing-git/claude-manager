//! The Dock and taskbar icon of an account's desktop app: Claude Desktop's own icon from the
//! account's Linux (or a fallback drawn here), with a badge that tells the account apart.
//!
//! The badge is the account's avatar as the app draws it beside the name (its picture, or its
//! initial on its colour), cut out of the icon's bottom-right corner. Everything is drawn in
//! code at the size asked; only the initial goes through the platform's text system.

mod badge;
mod canvas;
mod colors;
mod encode;
mod fallback;
mod glyph;
mod guest;
mod layout;
mod picture;
#[cfg(test)]
mod samples;
mod shape;
#[cfg(test)]
mod test_support;

use cm_model::Color;
use image::RgbaImage;

use self::badge::BadgeLook;
use self::canvas::Canvas;
use self::layout::Layout;

// The Dock takes a PNG, the taskbar an `.ico`: each system uses one of the two.
#[cfg_attr(not(windows), allow(unused_imports))]
pub(crate) use self::encode::encode_ico;
#[cfg_attr(not(target_os = "macos"), allow(unused_imports))]
pub(crate) use self::encode::encode_png;
pub(crate) use self::guest::decode_guest_icon;

/// The largest icon drawn: the Dock's, magnified on a Retina display.
const MAX_SIDE: u32 = 1024;

/// How the app shows an account: what its badge is made of.
#[derive(Clone, PartialEq, Eq)]
pub(crate) struct AccountLook {
    pub(crate) name: String,
    pub(crate) color: Color,
    /// The account's picture as `instance.avatar` returns it (PNG bytes, the `data:` URL
    /// decoded); anything that does not decode shows the initial instead.
    pub(crate) picture: Option<Vec<u8>>,
    /// Off (設定 › 外觀): Claude Desktop's icon alone.
    pub(crate) has_badge: bool,
}

impl std::fmt::Debug for AccountLook {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter
            .debug_struct("AccountLook")
            .field("color", &self.color)
            .field("picture_bytes", &self.picture.as_ref().map(Vec::len))
            .finish_non_exhaustive()
    }
}

impl AccountLook {
    fn prepared(&self) -> BadgeLook {
        BadgeLook {
            initial: glyph::initial_of(&self.name),
            color: self.color,
            picture: self.picture.as_deref().and_then(picture::decode_picture),
        }
    }
}

#[derive(Debug, thiserror::Error)]
pub(crate) enum IconError {
    #[error("the icon is {bytes} bytes, more than the {limit} allowed")]
    TooLarge { bytes: usize, limit: usize },
    #[error("the icon is not a PNG")]
    NotPng,
    #[error("the icon is {width}×{height} pixels, not a square between 16 and 1024")]
    Dimensions { width: u32, height: u32 },
    #[error("the icon does not decode")]
    Decode(#[source] image::ImageError),
    #[error("the icon does not encode")]
    Encode(#[source] image::ImageError),
}

/// The account's icon at `side` pixels (at most 1024), laid out for this system's Dock or
/// taskbar: `base` (from [`decode_guest_icon`]) or, until Linux has sent it, the fallback, with
/// the account's badge at the bottom right unless it has none. Pure computation: a few
/// milliseconds at 256 pixels, safe on any thread.
pub(crate) fn compose(base: Option<&RgbaImage>, look: &AccountLook, side: u32) -> RgbaImage {
    let badge = look.has_badge.then(|| look.prepared());
    compose_with(base, badge.as_ref(), side, Layout::native())
}

fn compose_with(
    base: Option<&RgbaImage>,
    badge: Option<&BadgeLook>,
    side: u32,
    layout: Layout,
) -> RgbaImage {
    let side = side.clamp(1, MAX_SIDE);
    let (mut canvas, body) = match base {
        Some(base) => {
            let canvas = Canvas::from_image(base, layout::base_region(base, layout, side), side);
            let body =
                layout::canvas_body(&canvas).unwrap_or_else(|| layout::body_bounds(layout, side));
            (canvas, body)
        }
        None => {
            let mut canvas = Canvas::new(side);
            let body = layout::body_bounds(layout, side);
            fallback::paint(&mut canvas, body, layout);
            (canvas, body)
        }
    };
    if let Some(badge) = badge {
        let placement = layout::badge_placement(body, side);
        badge::paint(&mut canvas, &placement, badge);
    }
    canvas.to_image()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn look(name: &str, color: Color) -> AccountLook {
        AccountLook {
            name: name.to_owned(),
            color,
            picture: None,
            has_badge: true,
        }
    }

    /// The badge's middle pixel and the colour the avatar has there.
    fn badge_center(side: u32, layout: Layout, base: Option<&RgbaImage>) -> (u32, u32) {
        let body = match base {
            Some(base) => {
                let canvas =
                    Canvas::from_image(base, layout::base_region(base, layout, side), side);
                layout::canvas_body(&canvas).unwrap()
            }
            None => layout::body_bounds(layout, side),
        };
        let placement = layout::badge_placement(body, side);
        (
            placement.left + placement.side / 2,
            placement.top + placement.side / 2,
        )
    }

    fn colour_in_middle(color: Color, side: u32, layout: Layout) -> [u8; 4] {
        let body = layout::body_bounds(layout, side);
        let placement = layout::badge_placement(body, side);
        badge::with_sheen(
            colors::badge_fill(color),
            placement.side / 2,
            placement.side,
        )
        .to_rgba8()
    }

    #[test]
    fn composes_the_side_asked() {
        let base = test_support::guest_icon(256);
        let account = look("work", Color::Blue);
        for side in [16, 32, 64, 128, 256, 512] {
            assert_eq!(
                compose(Some(&base), &account, side).dimensions(),
                (side, side)
            );
            assert_eq!(compose(None, &account, side).dimensions(), (side, side));
        }
        assert_eq!(compose(None, &account, 0).dimensions(), (1, 1));
    }

    #[test]
    fn the_badge_shows_the_account_colour_without_a_picture() {
        let base = test_support::guest_icon(256);
        for color in [Color::Blue, Color::Green, Color::Graphite] {
            // The counter of an "O" leaves the badge's middle bare on every platform.
            let account = look("o", color);
            let image = compose_with(Some(&base), Some(&account.prepared()), 256, Layout::Dock);
            let (x, y) = badge_center(256, Layout::Dock, Some(&base));
            let expected = colour_in_middle(color, 256, Layout::Dock);
            let found = image.get_pixel(x, y).0;
            for channel in 0..3 {
                assert!(
                    found[channel].abs_diff(expected[channel]) <= 2,
                    "{color:?}: {found:?} vs {expected:?}"
                );
            }
        }
    }

    #[test]
    fn without_a_badge_the_icon_is_the_guests_alone() {
        let base = test_support::guest_icon(256);
        let plain = AccountLook {
            has_badge: false,
            ..look("work", Color::Blue)
        };
        let alone = compose_with(Some(&base), None, 256, Layout::native());
        assert_eq!(compose(Some(&base), &plain, 256), alone);
        assert_ne!(compose(Some(&base), &look("work", Color::Blue), 256), alone);
        // Another account's is the same icon: nothing of the account is left in it.
        let other = AccountLook {
            has_badge: false,
            ..look("home", Color::Pink)
        };
        assert_eq!(compose(Some(&base), &other, 256), alone);
        assert_eq!(compose(None, &plain, 128), compose(None, &other, 128));
    }

    #[test]
    fn a_picture_replaces_the_initial() {
        let picture = test_support::png(&test_support::solid(512, 512, [255, 0, 255, 255]));
        let account = AccountLook {
            picture: Some(picture),
            ..look("work", Color::Blue)
        };
        let image = compose_with(None, Some(&account.prepared()), 128, Layout::Dock);
        let (x, y) = badge_center(128, Layout::Dock, None);
        assert_eq!(image.get_pixel(x, y).0, [255, 0, 255, 255]);
        let broken = AccountLook {
            picture: Some(b"not a picture".to_vec()),
            ..look("o", Color::Blue)
        };
        let image = compose_with(None, Some(&broken.prepared()), 128, Layout::Dock);
        let fill = colour_in_middle(Color::Blue, 128, Layout::Dock);
        assert!(
            image.get_pixel(x, y).0[2].abs_diff(fill[2]) <= 2,
            "falls back to the colour"
        );
    }

    #[test]
    fn small_sizes_show_the_colour_alone() {
        let picture = test_support::png(&test_support::solid(64, 64, [255, 0, 255, 255]));
        let account = AccountLook {
            picture: Some(picture),
            ..look("W", Color::Teal)
        };
        for side in [16, 20, 24, 32] {
            let image = compose_with(None, Some(&account.prepared()), side, Layout::Taskbar);
            let (x, y) = badge_center(side, Layout::Taskbar, None);
            let fill = colour_in_middle(Color::Teal, side, Layout::Taskbar);
            let found = image.get_pixel(x, y).0;
            for channel in 0..3 {
                assert!(
                    found[channel].abs_diff(fill[channel]) <= 2,
                    "{side}: {found:?}"
                );
            }
        }
    }

    #[test]
    fn debug_leaves_out_the_name_and_picture() {
        let account = AccountLook {
            picture: Some(vec![1, 2, 3]),
            ..look("Secret project", Color::Pink)
        };
        let printed = format!("{account:?}");
        assert!(!printed.contains("Secret") && printed.contains("picture_bytes: Some(3)"));
    }
}
