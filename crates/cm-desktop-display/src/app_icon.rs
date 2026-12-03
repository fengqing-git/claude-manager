//! The session's app's own icon, as its package installs it, for this computer's Dock or
//! taskbar. Claude Desktop's package (6.28899.6) ships `claude-desktop.png` in the hicolor
//! theme up to 256 pixels and in `pixmaps`; Google Chrome's installs `google-chrome.png` in the
//! theme. The largest one found is sent.

use std::fs::File;
use std::io::Read;
use std::path::{Path, PathBuf};

use cm_desktop_wire::MAX_APP_ICON_BYTES;

use crate::app_spec::AppKind;

/// Theme sizes to try, largest first.
const SIZES: [u32; 5] = [512, 256, 192, 128, 64];
const PNG_SIGNATURE: [u8; 8] = [0x89, b'P', b'N', b'G', b'\r', b'\n', 0x1a, b'\n'];

/// The largest PNG of the icon under `root` (`/` in Linux), if any fits the wire's limit.
pub(crate) fn read(root: &Path, app: AppKind) -> Option<Vec<u8>> {
    candidates(root, app)
        .into_iter()
        .find_map(|path| read_png(&path))
}

fn candidates(root: &Path, app: AppKind) -> Vec<PathBuf> {
    let spec = app.spec();
    let theme = root.join("usr/share/icons/hicolor");
    SIZES
        .iter()
        .map(|size| {
            theme
                .join(format!("{size}x{size}"))
                .join("apps")
                .join(format!("{}.png", spec.icon_name))
        })
        .chain(spec.other_icons.iter().map(|path| root.join(path)))
        .collect()
}

/// A regular file that starts like a PNG and is no larger than the limit.
fn read_png(path: &Path) -> Option<Vec<u8>> {
    let file = File::open(path).ok()?;
    if !file.metadata().ok()?.is_file() {
        return None;
    }
    let mut bytes = Vec::new();
    let limit = u64::try_from(MAX_APP_ICON_BYTES).ok()? + 1;
    file.take(limit).read_to_end(&mut bytes).ok()?;
    let fits = !bytes.is_empty() && bytes.len() <= MAX_APP_ICON_BYTES;
    (fits && bytes.starts_with(&PNG_SIGNATURE)).then_some(bytes)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn place(root: &Path, relative: &str, bytes: &[u8]) {
        let path = root.join(relative);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, bytes).unwrap();
    }

    fn png(marker: u8) -> Vec<u8> {
        let mut bytes = PNG_SIGNATURE.to_vec();
        bytes.push(marker);
        bytes
    }

    #[test]
    fn sends_the_largest_theme_icon() {
        let root = tempfile::tempdir().unwrap();
        place(
            root.path(),
            "usr/share/icons/hicolor/128x128/apps/claude-desktop.png",
            &png(128),
        );
        place(
            root.path(),
            "usr/share/icons/hicolor/256x256/apps/claude-desktop.png",
            &png(255),
        );
        place(root.path(), "usr/share/pixmaps/claude-desktop.png", &png(1));
        assert_eq!(read(root.path(), AppKind::Claude), Some(png(255)));
    }

    #[test]
    fn falls_back_to_pixmaps_and_skips_what_is_not_a_small_png() {
        let root = tempfile::tempdir().unwrap();
        place(
            root.path(),
            "usr/share/icons/hicolor/512x512/apps/claude-desktop.png",
            b"<svg/>",
        );
        let mut huge = png(0);
        huge.resize(MAX_APP_ICON_BYTES + 1, 0);
        place(
            root.path(),
            "usr/share/icons/hicolor/256x256/apps/claude-desktop.png",
            &huge,
        );
        std::fs::create_dir_all(
            root.path()
                .join("usr/share/icons/hicolor/128x128/apps/claude-desktop.png"),
        )
        .unwrap();
        place(root.path(), "usr/share/pixmaps/claude-desktop.png", &png(7));
        assert_eq!(read(root.path(), AppKind::Claude), Some(png(7)));
    }

    #[test]
    fn sends_nothing_without_an_icon() {
        let root = tempfile::tempdir().unwrap();
        assert_eq!(read(root.path(), AppKind::Claude), None);
        assert_eq!(read(root.path(), AppKind::Chrome), None);
    }

    #[test]
    fn sends_google_chrome_its_own_icon() {
        let root = tempfile::tempdir().unwrap();
        place(
            root.path(),
            "usr/share/icons/hicolor/256x256/apps/claude-desktop.png",
            &png(1),
        );
        place(
            root.path(),
            "opt/google/chrome/product_logo_256.png",
            &png(2),
        );
        assert_eq!(read(root.path(), AppKind::Chrome), Some(png(2)));
        place(
            root.path(),
            "usr/share/icons/hicolor/128x128/apps/google-chrome.png",
            &png(3),
        );
        assert_eq!(read(root.path(), AppKind::Chrome), Some(png(3)));
        assert_eq!(read(root.path(), AppKind::Claude), Some(png(1)));
    }
}
