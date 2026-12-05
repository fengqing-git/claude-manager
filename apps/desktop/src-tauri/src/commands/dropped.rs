//! What the person just dropped on the main window, for the page to use: the web view reports
//! dropped files by path only. The shell remembers the paths of the latest native drop and
//! reads only those, so the page can never name a file on its own, and only a regular file of
//! bounded size that no link leads to (`nofollow`). A picture to show and use must start like
//! one and be no larger than an avatar may be, or a wallpaper when the page says the picture
//! is for one; a file to attach to a message may be of any kind.

use std::fs::Metadata;
use std::io::Read;
use std::path::{Path, PathBuf};
use std::sync::Mutex;

use cm_proto::{
    ApiError, ErrorCode, MAX_AVATAR_INPUT_BYTES, MAX_CHAT_FILE_BYTES, MAX_WALLPAPER_INPUT_BYTES,
};
use serde::Deserialize;
use tauri::ipc::Response;
use tauri::{DragDropEvent, Manager, Runtime, State, Window, WindowEvent};

use super::host::MAX_PATH_BYTES;
use crate::nofollow::{self, OpenError};
use crate::window;

/// What one drop is remembered of, as the page also keeps (`MAX_DROPPED` in tauri/host.ts).
const MAX_REMEMBERED: usize = 20;

/// The largest dropped file the page may take: as large as a message may attach.
const MAX_FILE_BYTES: u64 = MAX_CHAT_FILE_BYTES as u64;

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

    /// The path the page names, once it is one the person did just drop.
    fn allowed(&self, path: &str) -> Result<PathBuf, ApiError> {
        if path.is_empty() || path.len() > MAX_PATH_BYTES || !self.contains(Path::new(path)) {
            return Err(ApiError::invalid_request(
                "only a file dropped on the window can be read",
            ));
        }
        Ok(PathBuf::from(path))
    }
}

/// Keeps the paths of each drop on the main window; any later drop replaces them. It takes
/// window events: Tauri reports a drop on a web view that fills its window, as the main one
/// does, to window handlers only, never as a web view event. The page hears of the drop in the
/// same turn of the main thread, so what it then asks is handled after the paths are kept.
pub(crate) fn on_window_event<R: Runtime>(dropped_on: &Window<R>, event: &WindowEvent) {
    if let WindowEvent::DragDrop(DragDropEvent::Drop { paths, .. }) = event
        && dropped_on.label() == window::MAIN
    {
        dropped_on.state::<DroppedPaths>().remember(paths);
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
    let path = dropped.allowed(&path)?;
    let max_bytes = purpose.unwrap_or_default().max_bytes();
    let bytes = tokio::task::spawn_blocking(move || read_picture(&path, max_bytes))
        .await
        .map_err(|_| ApiError::internal("reading the dropped file did not finish"))??;
    Ok(Response::new(bytes))
}

/// The bytes of any file from the latest drop, as an `ArrayBuffer`, for the page to attach to
/// a message.
#[tauri::command]
pub(crate) async fn dropped_file_read(
    dropped: State<'_, DroppedPaths>,
    path: String,
) -> Result<Response, ApiError> {
    let path = dropped.allowed(&path)?;
    let bytes = tokio::task::spawn_blocking(move || read_file(&path, MAX_FILE_BYTES))
        .await
        .map_err(|_| ApiError::internal("reading the dropped file did not finish"))??;
    Ok(Response::new(bytes))
}

/// Any regular file of at most `max_bytes` that no link leads to; blocking.
fn read_file(path: &Path, max_bytes: u64) -> Result<Vec<u8>, ApiError> {
    // Looked at before it is opened: Windows does not open a folder as a file, and opening a
    // device may act on it.
    check_file(
        &std::fs::metadata(path).map_err(|_| missing_file())?,
        max_bytes,
    )?;
    let file = nofollow::open(path).map_err(|error| match error {
        OpenError::Link => through_a_link(),
        OpenError::Other => missing_file(),
    })?;
    // And again once open: the path may name something else by now.
    check_file(&file.metadata().map_err(|_| missing_file())?, max_bytes)?;
    read_at_most(file, max_bytes)
}

fn check_file(metadata: &Metadata, max_bytes: u64) -> Result<(), ApiError> {
    if metadata.is_dir() {
        return Err(ApiError::invalid_request("the dropped item is a folder")
            .with_param("reason", "folder"));
    }
    if !metadata.is_file() {
        return Err(ApiError::invalid_request("the dropped item is not a file"));
    }
    if metadata.len() > max_bytes {
        return Err(too_large());
    }
    Ok(())
}

/// Everything `source` holds, unless that is more than `max_bytes`: a file may grow while it
/// is read.
fn read_at_most(source: impl Read, max_bytes: u64) -> Result<Vec<u8>, ApiError> {
    let mut bytes = Vec::new();
    source
        .take(max_bytes + 1)
        .read_to_end(&mut bytes)
        .map_err(|_| missing_file())?;
    if bytes.len() as u64 > max_bytes {
        return Err(too_large());
    }
    Ok(bytes)
}

fn missing_file() -> ApiError {
    ApiError::not_found("file", "the dropped file")
}

fn through_a_link() -> ApiError {
    ApiError::invalid_request("the dropped file is reached through a link")
        .with_param("reason", "link")
}

fn too_large() -> ApiError {
    ApiError::invalid_request("the dropped file is larger than allowed")
        .with_param("reason", "tooLarge")
}

fn read_picture(path: &Path, max_bytes: u64) -> Result<Vec<u8>, ApiError> {
    let unusable = |message: &str| {
        ApiError::new(ErrorCode::AvatarInvalid, message.to_owned()).with_param("field", "image")
    };
    let file = nofollow::open(path).map_err(|error| match error {
        OpenError::Link => {
            unusable("the dropped file is reached through a link").with_param("reason", "link")
        }
        OpenError::Other => missing_file(),
    })?;
    let metadata = file.metadata().map_err(|_| missing_file())?;
    if !metadata.is_file() {
        return Err(unusable("the dropped item is not a file"));
    }
    if metadata.len() == 0 || metadata.len() > max_bytes {
        return Err(unusable("the picture is empty or larger than allowed"));
    }
    let mut bytes = Vec::new();
    file.take(max_bytes + 1)
        .read_to_end(&mut bytes)
        .map_err(|_| missing_file())?;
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
    use std::fs::File;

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
    fn allows_only_a_path_of_the_latest_drop() {
        let dropped = DroppedPaths::default();
        dropped.remember(&[PathBuf::from("/Users/a/report.pdf")]);
        assert_eq!(
            dropped.allowed("/Users/a/report.pdf").unwrap(),
            Path::new("/Users/a/report.pdf")
        );
        for other in ["", "/Users/a/other.pdf", "/Users/a/x/../report.pdf"] {
            let error = dropped.allowed(other).unwrap_err();
            assert_eq!(error.code, ErrorCode::InvalidRequest, "{other}");
            assert_eq!(error.param("reason"), None, "{other}");
        }
    }

    #[test]
    fn reads_any_file_up_to_the_limit() {
        assert_eq!(MAX_FILE_BYTES, 31_457_280);
        let folder = tempfile::tempdir().unwrap();
        for (name, content) in [("report.pdf", &b"%PDF-1.7\n\0\xff"[..]), ("empty", b"")] {
            let path = folder.path().join(name);
            std::fs::write(&path, content).unwrap();
            assert_eq!(read_file(&path, MAX_FILE_BYTES).unwrap(), content, "{name}");
        }
        let large = folder.path().join("large.xlsx");
        let file = File::create(&large).unwrap();
        file.set_len(MAX_FILE_BYTES).unwrap();
        assert_eq!(
            read_file(&large, MAX_FILE_BYTES).unwrap().len() as u64,
            MAX_FILE_BYTES
        );
        file.set_len(MAX_FILE_BYTES + 1).unwrap();
        let error = read_file(&large, MAX_FILE_BYTES).unwrap_err();
        assert_eq!(error.code, ErrorCode::InvalidRequest);
        assert_eq!(error.param("reason"), Some("tooLarge"));
    }

    #[test]
    fn refuses_a_folder_a_missing_file_and_one_that_keeps_growing() {
        let folder = tempfile::tempdir().unwrap();
        let error = read_file(folder.path(), MAX_FILE_BYTES).unwrap_err();
        assert_eq!(error.code, ErrorCode::InvalidRequest);
        assert_eq!(error.param("reason"), Some("folder"));
        assert_eq!(
            read_file(&folder.path().join("missing.pdf"), MAX_FILE_BYTES)
                .unwrap_err()
                .code,
            ErrorCode::NotFound
        );
        // A source without an end stands for a file that grows past the size it was seen with.
        let error = read_at_most(std::io::repeat(0), 1024).unwrap_err();
        assert_eq!(error.code, ErrorCode::InvalidRequest);
        assert_eq!(error.param("reason"), Some("tooLarge"));
    }

    #[cfg(unix)]
    #[test]
    fn refuses_a_file_reached_through_a_link() {
        use std::os::unix::fs::symlink;

        let folder = tempfile::tempdir().unwrap();
        let root = folder.path();
        std::fs::create_dir(root.join("keys")).unwrap();
        std::fs::write(root.join("keys/id_ed25519"), b"secret").unwrap();
        symlink(root.join("keys/id_ed25519"), root.join("build.log")).unwrap();
        symlink(root.join("keys"), root.join("logs")).unwrap();

        for name in ["build.log", "logs/id_ed25519"] {
            let error = read_file(&root.join(name), MAX_FILE_BYTES).unwrap_err();
            assert_eq!(error.code, ErrorCode::InvalidRequest, "{name}");
            assert_eq!(error.param("reason"), Some("link"), "{name}");
        }
        // A folder is still told as one, which the page may then mention.
        let error = read_file(&root.join("logs"), MAX_FILE_BYTES).unwrap_err();
        assert_eq!(error.param("reason"), Some("folder"));

        std::fs::write(root.join("keys/photo.png"), b"\x89PNG\r\n\x1a\nprivate").unwrap();
        symlink(root.join("keys/photo.png"), root.join("shot.png")).unwrap();
        for name in ["shot.png", "logs/photo.png"] {
            let error = read_picture(&root.join(name), MAX_AVATAR_INPUT_BYTES).unwrap_err();
            assert_eq!(error.code, ErrorCode::AvatarInvalid, "{name}");
            assert_eq!(error.param("reason"), Some("link"), "{name}");
        }
    }

    #[test]
    fn reads_files_named_in_any_writing() {
        let folder = tempfile::tempdir().unwrap();
        let inner = folder.path().join("会議資料 café");
        std::fs::create_dir(&inner).unwrap();
        // Accents joined and apart: a Mac may spell a name either way.
        for name in [
            "財務報告 2026.xlsx",
            "Ünïcode ñ.txt",
            "re\u{301}sume\u{301}.pdf",
        ] {
            let path = inner.join(name);
            std::fs::write(&path, name).unwrap();
            assert_eq!(
                read_file(&path, MAX_FILE_BYTES).unwrap(),
                name.as_bytes(),
                "{name}"
            );
        }
    }

    #[cfg(target_os = "macos")]
    #[test]
    fn never_waits_on_a_fifo_or_a_device() {
        let folder = tempfile::tempdir().unwrap();
        let fifo = folder.path().join("fifo");
        nix::unistd::mkfifo(&fifo, nix::sys::stat::Mode::S_IRWXU).unwrap();
        for path in [fifo.as_path(), Path::new("/dev/zero")] {
            let error = read_file(path, MAX_FILE_BYTES).unwrap_err();
            assert_eq!(error.code, ErrorCode::InvalidRequest, "{}", path.display());
            assert_eq!(error.param("reason"), None, "{}", path.display());
        }
        // The opening alone, as when a FIFO takes the file's place after the first look.
        let (sender, opened) = std::sync::mpsc::channel();
        std::thread::spawn(move || sender.send(nofollow::open(&fifo).is_ok()));
        let opened = opened.recv_timeout(std::time::Duration::from_secs(10));
        assert_eq!(opened, Ok(true), "opening a FIFO waited for a writer");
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
