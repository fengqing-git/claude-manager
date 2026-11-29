//! A picture the person just dropped on the main window, for the page to show and use: the
//! web view reports dropped files by path only. The shell remembers the paths of the latest
//! native drop and reads only those, so the page can never name a file on its own, and only a
//! regular file of bounded size that starts like a picture: as large as an avatar may be, or a
//! wallpaper when the page says the picture is for one.

use std::io::Read;
use std::path::{Path, PathBuf};
use std::sync::Mutex;

use cm_proto::{ApiError, ErrorCode, MAX_AVATAR_INPUT_BYTES, MAX_WALLPAPER_INPUT_BYTES};
use serde::Deserialize;
use tauri::ipc::Response;
use tauri::{DragDropEvent, Manager, Runtime, State, Webview, WebviewEvent};

use super::host::MAX_PATH_BYTES;
use crate::window;

/// What one drop is remembered of, as the page also keeps (`MAX_DROPPED` in tauri/host.ts).
const MAX_REMEMBERED: usize = 20;

/// The paths of the latest drop on the main window.
#[derive(Default)]
pub(crate) struct DroppedPaths(Mutex<Vec<PathBuf>>);

impl DroppedPaths {
    fn remember(&self, paths: &[PathBuf]) {
        let mut remembered = self.0.lock().unwrap_or_else(|poison| poison.into_inner());
        *remembered = paths.iter().take(MAX_REMEMBERED).cloned().collect();
    }

    fn contains(&self, path: &Path) -> bool {
        self.0
            .lock()
            .unwrap_or_else(|poison| poison.into_inner())
            .iter()
            .any(|dropped| dropped == path)
    }
}

/// Keeps the paths of each drop on the main window; any later drop replaces them.
pub(crate) fn on_webview_event<R: Runtime>(webview: &Webview<R>, event: &WebviewEvent) {
    if let WebviewEvent::DragDrop(DragDropEvent::Drop { paths, .. }) = event
        && webview.label() == window::MAIN
    {
        webview.state::<DroppedPaths>().remember(paths);
    }
}

/// What the dropped picture is for, which decides how large it may be.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) enum PictureUse {
    #[default]
    Avatar,
    Wallpaper,
}

impl PictureUse {
    fn max_bytes(self) -> u64 {
        match self {
            Self::Avatar => MAX_AVATAR_INPUT_BYTES,
            Self::Wallpaper => MAX_WALLPAPER_INPUT_BYTES,
        }
    }
}

/// The bytes of a picture from the latest drop, as an `ArrayBuffer`.
#[tauri::command]
pub(crate) async fn dropped_image_read(
    dropped: State<'_, DroppedPaths>,
    path: String,
    purpose: Option<PictureUse>,
) -> Result<Response, ApiError> {
    if path.is_empty() || path.len() > MAX_PATH_BYTES || !dropped.contains(Path::new(&path)) {
        return Err(ApiError::invalid_request(
            "only a file dropped on the window can be read",
        ));
    }
    let max_bytes = purpose.unwrap_or_default().max_bytes();
    let bytes = tokio::task::spawn_blocking(move || read_picture(Path::new(&path), max_bytes))
        .await
        .map_err(|_| ApiError::internal("reading the dropped file did not finish"))??;
    Ok(Response::new(bytes))
}

fn read_picture(path: &Path, max_bytes: u64) -> Result<Vec<u8>, ApiError> {
    let unusable = |message: &str| {
        ApiError::new(ErrorCode::AvatarInvalid, message.to_owned()).with_param("field", "image")
    };
    let file =
        std::fs::File::open(path).map_err(|_| ApiError::not_found("file", "the dropped file"))?;
    let metadata = file
        .metadata()
        .map_err(|_| ApiError::not_found("file", "the dropped file"))?;
    if !metadata.is_file() {
        return Err(unusable("the dropped item is not a file"));
    }
    if metadata.len() == 0 || metadata.len() > max_bytes {
        return Err(unusable("the picture is empty or larger than allowed"));
    }
    let mut bytes = Vec::new();
    file.take(max_bytes + 1)
        .read_to_end(&mut bytes)
        .map_err(|_| ApiError::not_found("file", "the dropped file"))?;
    if bytes.len() as u64 > max_bytes {
        return Err(unusable("the picture is larger than allowed"));
    }
    if !looks_like_a_picture(&bytes) {
        return Err(unusable("the dropped file is not a picture"));
    }
    Ok(bytes)
}

/// PNG, JPEG, GIF, WebP, or HEIC/HEIF/AVIF (which the page may convert where its web view
/// can show them).
fn looks_like_a_picture(bytes: &[u8]) -> bool {
    const HEIF_BRANDS: [&[u8; 4]; 9] = [
        b"heic", b"heix", b"hevc", b"hevx", b"heim", b"heis", b"mif1", b"msf1", b"avif",
    ];
    bytes.starts_with(b"\x89PNG\r\n\x1a\n")
        || bytes.starts_with(&[0xff, 0xd8, 0xff])
        || bytes.starts_with(b"GIF87a")
        || bytes.starts_with(b"GIF89a")
        || (bytes.len() >= 12 && &bytes[..4] == b"RIFF" && &bytes[8..12] == b"WEBP")
        || (bytes.len() >= 12
            && &bytes[4..8] == b"ftyp"
            && HEIF_BRANDS
                .iter()
                .any(|brand| &bytes[8..12] == brand.as_slice()))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn remembers_only_the_latest_drop() {
        let dropped = DroppedPaths::default();
        assert!(!dropped.contains(Path::new("/Users/a/photo.png")));
        dropped.remember(&[PathBuf::from("/Users/a/photo.png")]);
        assert!(dropped.contains(Path::new("/Users/a/photo.png")));
        assert!(!dropped.contains(Path::new("/Users/a/other.png")));
        dropped.remember(&[PathBuf::from("/Users/a/other.png")]);
        assert!(!dropped.contains(Path::new("/Users/a/photo.png")));
        let many: Vec<PathBuf> = (0..30).map(|n| PathBuf::from(format!("/p/{n}"))).collect();
        dropped.remember(&many);
        assert!(dropped.contains(Path::new("/p/19")));
        assert!(!dropped.contains(Path::new("/p/20")));
    }

    #[test]
    fn reads_pictures_and_refuses_everything_else() {
        let folder = tempfile::tempdir().unwrap();
        let png = folder.path().join("photo.png");
        std::fs::write(&png, b"\x89PNG\r\n\x1a\nrest").unwrap();
        assert_eq!(
            read_picture(&png, MAX_AVATAR_INPUT_BYTES).unwrap(),
            b"\x89PNG\r\n\x1a\nrest"
        );
        let heic = folder.path().join("photo.heic");
        std::fs::write(&heic, b"\0\0\0\x18ftypheic\0\0\0\0mif1heic").unwrap();
        assert!(read_picture(&heic, MAX_AVATAR_INPUT_BYTES).is_ok());

        let text = folder.path().join("notes.txt");
        std::fs::write(&text, b"secret notes").unwrap();
        assert_eq!(
            read_picture(&text, MAX_AVATAR_INPUT_BYTES)
                .unwrap_err()
                .code,
            ErrorCode::AvatarInvalid
        );
        let empty = folder.path().join("empty.png");
        std::fs::write(&empty, b"").unwrap();
        assert_eq!(
            read_picture(&empty, MAX_AVATAR_INPUT_BYTES)
                .unwrap_err()
                .code,
            ErrorCode::AvatarInvalid
        );
        let large = folder.path().join("large.png");
        let file = std::fs::File::create(&large).unwrap();
        file.set_len(MAX_AVATAR_INPUT_BYTES + 1).unwrap();
        assert_eq!(
            read_picture(&large, MAX_AVATAR_INPUT_BYTES)
                .unwrap_err()
                .code,
            ErrorCode::AvatarInvalid
        );
        assert!(
            read_picture(folder.path(), MAX_AVATAR_INPUT_BYTES).is_err(),
            "a folder is no picture"
        );
        assert_eq!(
            read_picture(&folder.path().join("missing.png"), MAX_AVATAR_INPUT_BYTES)
                .unwrap_err()
                .code,
            ErrorCode::NotFound
        );
    }

    #[test]
    fn a_wallpaper_may_be_larger_than_an_avatar() {
        assert_eq!(PictureUse::default(), PictureUse::Avatar);
        let purpose: PictureUse = serde_json::from_str("\"wallpaper\"").unwrap();
        assert_eq!(purpose.max_bytes(), MAX_WALLPAPER_INPUT_BYTES);
        assert!(serde_json::from_str::<PictureUse>("\"anything\"").is_err());

        let folder = tempfile::tempdir().unwrap();
        let large = folder.path().join("8k.png");
        let mut bytes = b"\x89PNG\r\n\x1a\n".to_vec();
        bytes.resize(MAX_AVATAR_INPUT_BYTES as usize + 1, 0);
        std::fs::write(&large, &bytes).unwrap();
        assert_eq!(
            read_picture(&large, PictureUse::Avatar.max_bytes())
                .unwrap_err()
                .code,
            ErrorCode::AvatarInvalid
        );
        assert_eq!(
            read_picture(&large, PictureUse::Wallpaper.max_bytes())
                .unwrap()
                .len(),
            bytes.len()
        );
        let file = std::fs::File::create(&large).unwrap();
        file.set_len(MAX_WALLPAPER_INPUT_BYTES + 1).unwrap();
        assert_eq!(
            read_picture(&large, PictureUse::Wallpaper.max_bytes())
                .unwrap_err()
                .code,
            ErrorCode::AvatarInvalid
        );
    }
}
