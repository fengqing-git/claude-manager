//! A picture a conversation names, for the app's own viewer: without VS Code, `open_in_editor`
//! would show its bytes as text. The page names an account and a path of its Linux, never one of
//! this computer; what leaves the shell is a picture by its first bytes, from inside a folder
//! that account sees, and nothing else.

use std::fs;
use std::io::{self, Read as _};
use std::path::{Path, PathBuf};

use cm_proto::{ApiError, method};
use tauri::ipc::Response;
use tauri::{State, Webview};

use super::target::{self, Kind, Refusal};
use super::{Request, refused, shared_roots};
use crate::commands::daemon::check_main;
use crate::commands::host::MAX_IMAGE_BYTES;
use crate::error::ShellError;
use crate::link::DaemonLink;
use crate::nofollow;

/// As many first bytes as tell what a picture is.
const HEAD_BYTES: u64 = 12;

/// The bytes of a PNG, JPEG, GIF or WebP file, as an `ArrayBuffer`.
#[tauri::command]
pub(crate) async fn shared_image_read(
    webview: Webview,
    link: State<'_, DaemonLink>,
    instance: String,
    path: String,
) -> Result<Response, ApiError> {
    check_main(&webview)?;
    let request = Request::parse(&instance, &path, None)?;
    let folders = link.call_typed::<method::FolderList>(()).await?;
    let roots = shared_roots(&folders, request.instance);
    let bytes = tokio::task::spawn_blocking(move || read(&request.path, &roots))
        .await
        .map_err(ShellError::from)??;
    Ok(Response::new(bytes))
}

/// Blocking. `path` is a host path whose links are not yet resolved.
fn read(path: &Path, roots: &[PathBuf]) -> Result<Vec<u8>, ApiError> {
    let target = target::resolve(path, roots).map_err(refused)?;
    if target.kind != Kind::File {
        return Err(not_a_picture());
    }
    read_resolved(&target.path).map_err(|failure| match failure {
        Failure::Moved => refused(Refusal::NotShared),
        Failure::Closed => closed(path, &target.path, roots),
        Failure::Broken(source) => {
            tracing::warn!(error = %source, "a picture could not be read to its end");
            unreadable()
        }
        Failure::TooLarge => ApiError::invalid_request("the picture is larger than allowed")
            .with_param("reason", "tooLarge"),
        Failure::NotPicture => not_a_picture(),
    })
}

#[derive(Debug)]
enum Failure {
    /// A link is on the way after all, put there since the path was resolved: it may lead anywhere.
    Moved,
    /// It does not open.
    Closed,
    Broken(io::Error),
    TooLarge,
    NotPicture,
}

/// Reads a file whose path has no link left in it, looking at what it is only once it is open.
fn read_resolved(path: &Path) -> Result<Vec<u8>, Failure> {
    let file = nofollow::open(path).map_err(|error| match error {
        nofollow::OpenError::Link => Failure::Moved,
        nofollow::OpenError::Other => Failure::Closed,
    })?;
    let metadata = file.metadata().map_err(Failure::Broken)?;
    if !metadata.is_file() {
        return Err(Failure::NotPicture);
    }
    let max_bytes = MAX_IMAGE_BYTES as u64;
    // It may grow while it is read.
    let mut source = file.take(max_bytes + 1);
    let mut bytes = Vec::new();
    source
        .by_ref()
        .take(HEAD_BYTES)
        .read_to_end(&mut bytes)
        .map_err(Failure::Broken)?;
    if !is_picture(&bytes) {
        return Err(Failure::NotPicture);
    }
    if metadata.len() > max_bytes {
        return Err(Failure::TooLarge);
    }
    source.read_to_end(&mut bytes).map_err(Failure::Broken)?;
    if bytes.len() as u64 > max_bytes {
        return Err(Failure::TooLarge);
    }
    Ok(bytes)
}

/// Why a file that was there a moment ago does not open: it is gone, this app may not read the
/// folder it is in, or it is only this file that may not be read or is taken by another program.
fn closed(path: &Path, real: &Path, roots: &[PathBuf]) -> ApiError {
    if fs::symlink_metadata(real).is_err() {
        return refused(Refusal::Missing);
    }
    // macOS keeps a folder from an app by not listing it: that the file is there it still tells.
    let is_kept_out = real.parent().is_some_and(|folder| {
        fs::read_dir(folder).is_err_and(|error| error.kind() == io::ErrorKind::PermissionDenied)
    });
    match target::folder_of(path, roots) {
        Some(folder) if is_kept_out => refused(Refusal::AccessDenied {
            folder: folder.to_owned(),
        }),
        _ => unreadable(),
    }
}

fn unreadable() -> ApiError {
    ApiError::invalid_request("the picture could not be read").with_param("reason", "unreadable")
}

fn not_a_picture() -> ApiError {
    ApiError::invalid_request("the file is not a picture the app shows")
        .with_param("reason", "notPicture")
}

/// PNG, JPEG, GIF or WebP, whatever the file is called. An SVG is not one: it is a document.
fn is_picture(head: &[u8]) -> bool {
    head.starts_with(b"\x89PNG\r\n\x1a\n")
        || head.starts_with(&[0xff, 0xd8, 0xff])
        || head.starts_with(b"GIF87a")
        || head.starts_with(b"GIF89a")
        || (head.starts_with(b"RIFF") && head.get(8..12) == Some(b"WEBP"))
}

#[cfg(test)]
mod tests {
    use cm_proto::ErrorCode;
    use pretty_assertions::assert_eq;
    use tempfile::TempDir;

    use super::*;

    const PNG: &[u8] = b"\x89PNG\r\n\x1a\npixels";

    /// A folder shared with the account and one that is not, side by side.
    struct Disk {
        _base: TempDir,
        shared: PathBuf,
        outside: PathBuf,
    }

    impl Disk {
        fn new() -> Self {
            let base = tempfile::tempdir().unwrap();
            let real =
                cm_platform::without_verbatim_prefix(&fs::canonicalize(base.path()).unwrap());
            let (shared, outside) = (real.join("shared"), real.join("outside"));
            fs::create_dir_all(shared.join("shots")).unwrap();
            fs::create_dir_all(&outside).unwrap();
            fs::write(shared.join("shots/page.png"), PNG).unwrap();
            fs::write(outside.join("private.png"), PNG).unwrap();
            Self {
                _base: base,
                shared,
                outside,
            }
        }

        fn read(&self, path: &Path) -> Result<Vec<u8>, ApiError> {
            read(path, std::slice::from_ref(&self.shared))
        }

        /// What the page is told of `path`: a code, and a reason with some.
        fn refusal(&self, path: &Path) -> (ErrorCode, Option<String>) {
            let error = self.read(path).unwrap_err();
            assert!(!error.message.contains("private"), "{error:?}");
            (error.code, error.param("reason").map(str::to_owned))
        }
    }

    fn because(reason: &str) -> (ErrorCode, Option<String>) {
        (ErrorCode::InvalidRequest, Some(reason.to_owned()))
    }

    #[test]
    fn reads_a_picture_in_a_shared_folder() {
        let disk = Disk::new();
        assert_eq!(disk.read(&disk.shared.join("shots/page.png")).unwrap(), PNG);
        for (name, bytes) in [
            ("photo.jpg", &b"\xff\xd8\xff\xe0rest"[..]),
            ("old.gif", b"GIF87a.."),
            ("new.gif", b"GIF89a.."),
            ("page.webp", b"RIFF\x10\0\0\0WEBPVP8 "),
            // By what it holds, not by its name.
            ("no-extension", PNG),
            ("called.txt", PNG),
        ] {
            let path = disk.shared.join(name);
            fs::write(&path, bytes).unwrap();
            assert_eq!(disk.read(&path).unwrap(), bytes, "{name}");
        }
    }

    #[test]
    fn refuses_what_is_no_picture_whatever_it_is_called() {
        let disk = Disk::new();
        for (name, bytes) in [
            ("secrets.png", &b"TOKEN=abc\n"[..]),
            ("empty.png", b""),
            ("cut.png", b"\x89PNG"),
            (
                "drawing.svg",
                b"<svg xmlns=\"http://www.w3.org/2000/svg\"/>",
            ),
            (
                "drawing.png",
                b"<svg xmlns=\"http://www.w3.org/2000/svg\"/>",
            ),
            ("sound.webp", b"RIFF\x10\0\0\0WAVEfmt "),
            ("photo.heic", b"\0\0\0\x18ftypheic\0\0\0\0"),
            ("report.pdf", b"%PDF-1.7\n"),
        ] {
            let path = disk.shared.join(name);
            fs::write(&path, bytes).unwrap();
            assert_eq!(disk.refusal(&path), because("notPicture"), "{name}");
        }
        assert_eq!(
            disk.refusal(&disk.shared.join("shots")),
            because("notPicture")
        );
        assert_eq!(
            disk.refusal(&disk.shared.join("gone.png")),
            (ErrorCode::NotFound, None)
        );
    }

    #[test]
    fn refuses_a_picture_past_the_limit() {
        use std::io::Write as _;

        let disk = Disk::new();
        let path = disk.shared.join("large.png");
        let mut file = fs::File::create(&path).unwrap();
        file.write_all(PNG).unwrap();
        file.set_len(MAX_IMAGE_BYTES as u64).unwrap();
        assert_eq!(disk.read(&path).unwrap().len(), MAX_IMAGE_BYTES);
        file.set_len(MAX_IMAGE_BYTES as u64 + 1).unwrap();
        assert_eq!(disk.refusal(&path), because("tooLarge"));
    }

    #[test]
    fn reads_nothing_outside_the_folders_the_account_sees() {
        let disk = Disk::new();
        let not_shared = (ErrorCode::FolderNotShared, None);
        for path in [
            disk.outside.join("private.png"),
            disk.outside.join("gone.png"),
            // A request with `..` is refused before it gets here; should one slip by, it is worked
            // out first.
            disk.shared.join("../outside/private.png"),
            disk.shared.join("shots/../../outside/private.png"),
        ] {
            assert_eq!(disk.refusal(&path), not_shared, "{path:?}");
        }
        assert_eq!(
            read(&disk.shared.join("shots/page.png"), &[])
                .unwrap_err()
                .code,
            ErrorCode::FolderNotShared
        );
        let account = "0190a5b2-7c3d-7e4f-8a1b-2c3d4e5f6a7b";
        for path in [
            "/shared/../outside/private.png",
            "/shared/..",
            "shots/a.png",
        ] {
            let refused = Request::parse(account, path, None).err().unwrap();
            assert_eq!(refused.code, ErrorCode::InvalidRequest, "{path}");
        }
    }

    #[cfg(unix)]
    #[test]
    fn follows_a_link_only_to_a_picture_in_a_shared_folder() {
        use std::os::unix::fs::symlink;

        let disk = Disk::new();
        let (shared, outside) = (&disk.shared, &disk.outside);
        symlink("shots/page.png", shared.join("latest.png")).unwrap();
        symlink("shots", shared.join("album")).unwrap();
        assert_eq!(disk.read(&shared.join("latest.png")).unwrap(), PNG);
        assert_eq!(disk.read(&shared.join("album/page.png")).unwrap(), PNG);

        symlink(outside.join("private.png"), shared.join("file.png")).unwrap();
        symlink("../outside/private.png", shared.join("up.png")).unwrap();
        symlink(outside, shared.join("folder")).unwrap();
        fs::create_dir(shared.join("deep")).unwrap();
        symlink(outside, shared.join("deep/folder")).unwrap();
        symlink("deep/folder", shared.join("twice")).unwrap();
        symlink(outside.join("gone.png"), shared.join("nowhere.png")).unwrap();
        for name in [
            "file.png",
            "up.png",
            "folder/private.png",
            "deep/folder/private.png",
            "twice/private.png",
            // Nor does it tell whether something is there.
            "folder/gone.png",
            "nowhere.png",
        ] {
            assert_eq!(
                disk.refusal(&shared.join(name)),
                (ErrorCode::FolderNotShared, None),
                "{name}"
            );
        }
    }

    /// As when the account's Linux changes the file for a link right after the look.
    #[cfg(unix)]
    #[test]
    fn opens_no_link_put_there_after_the_look() {
        use std::os::unix::fs::symlink;

        let disk = Disk::new();
        let file = disk.shared.join("shots/page.png");
        fs::remove_file(&file).unwrap();
        symlink(disk.outside.join("private.png"), &file).unwrap();
        assert!(matches!(read_resolved(&file), Err(Failure::Moved)));
        fs::remove_file(&file).unwrap();
        fs::remove_dir(disk.shared.join("shots")).unwrap();
        symlink(&disk.outside, disk.shared.join("shots")).unwrap();
        let inner = disk.shared.join("shots/private.png");
        assert!(matches!(read_resolved(&inner), Err(Failure::Moved)));
    }

    #[cfg(unix)]
    #[test]
    fn tells_a_file_it_may_not_read_from_a_folder_it_may_not_read() {
        use std::os::unix::fs::PermissionsExt as _;

        let disk = Disk::new();
        let (folder, file) = (
            disk.shared.join("shots"),
            disk.shared.join("shots/page.png"),
        );
        let allow = |path: &Path, mode| {
            fs::set_permissions(path, fs::Permissions::from_mode(mode)).unwrap();
        };
        allow(&file, 0o000);
        assert_eq!(disk.refusal(&file), because("unreadable"));

        // As macOS keeps one from an app: not listed, though what is in it is still there to see.
        allow(&folder, 0o300);
        let error = disk.read(&file).unwrap_err();
        allow(&folder, 0o700);
        assert_eq!(error.code, ErrorCode::FolderAccessDenied);
        let shared = disk.shared.display().to_string();
        assert_eq!(error.param("path"), Some(shared.as_str()));
    }

    /// As one a program is still writing, or has locked.
    #[cfg(windows)]
    #[test]
    fn says_that_a_picture_another_program_holds_cannot_be_read() {
        use std::os::windows::fs::OpenOptionsExt as _;

        let disk = Disk::new();
        let file = disk.shared.join("shots/page.png");
        let _held = fs::OpenOptions::new()
            .read(true)
            .share_mode(0)
            .open(&file)
            .unwrap();
        assert_eq!(disk.refusal(&file), because("unreadable"));
    }

    #[cfg(unix)]
    #[test]
    fn waits_on_no_socket() {
        let disk = Disk::new();
        let socket = disk.shared.join("s.png");
        let _listener = std::os::unix::net::UnixListener::bind(&socket).unwrap();
        assert_eq!(disk.refusal(&socket), (ErrorCode::InvalidRequest, None));
    }
}
