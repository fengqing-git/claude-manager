//! `store.image` (`docs/app-store.md`〈圖片〉): icons, screenshots and publishers' avatars need the
//! sign-in's token, so the daemon fetches them and keeps them under `<cache>/store/images`; a path
//! never changes what it shows. Only the store's image paths, only PNG, SVG, JPEG and WebP up to
//! 10 MiB, and only bytes that are what their name says; an avatar, which has no name, only WebP or
//! JPEG.

use std::io;
use std::path::{Path, PathBuf};

use base64::Engine;
use base64::engine::general_purpose::STANDARD;
use cm_proto::{ApiError, MAX_STORE_IMAGE_BYTES, PluginImage, StoreImageQuery};
use sha2::{Digest, Sha256};

use super::server::About;
use super::text::{extension, is_package_path, is_slug, is_uuid};
use super::{AppStore, saved};
use crate::auth::client::Call;
use crate::update::version::Version;

const FOLDER: &str = "images";
/// Images kept before the oldest go.
const MAX_KEPT: usize = 400;
/// What pruning leaves.
const KEEP: usize = 300;

impl AppStore {
    pub(crate) async fn image(&self, query: StoreImageQuery) -> Result<PluginImage, ApiError> {
        let path = query.path;
        let Some(kind) = kind_of(&path) else {
            return Err(
                ApiError::invalid_request("not an image of the store").with_param("field", "path")
            );
        };
        let name: String = Sha256::digest(path.as_bytes())
            .iter()
            .map(|byte| format!("{byte:02x}"))
            .collect();
        let file = self.cache_dir.join(FOLDER).join(name);
        let limit = MAX_STORE_IMAGE_BYTES;
        let cached = {
            let file = file.clone();
            tokio::task::spawn_blocking(move || saved::read_bytes(&file, limit))
                .await
                .ok()
                .flatten()
        };
        if let Some(bytes) = cached
            && let Some(kind) = kind.sniff(&bytes)
        {
            return Ok(data_url(kind, &bytes));
        }
        let call = Call::get(path.clone()).limit(usize::try_from(limit).unwrap_or(usize::MAX));
        let about = About {
            what: "image",
            reference: &path,
        };
        let bytes = self.ask(call, about).await?;
        let Some(kind) = kind.sniff(&bytes) else {
            tracing::warn!(path, "the store sent an image that is not one");
            return Err(ApiError::not_found("image", &path));
        };
        let image = data_url(kind, &bytes);
        saved::write_bytes(file.clone(), bytes).await;
        if let Some(folder) = file.parent().map(Path::to_owned) {
            drop(tokio::task::spawn_blocking(move || prune(&folder)));
        }
        Ok(image)
    }
}

/// What the store serves at a path.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Kind {
    /// An icon or a screenshot, of the type its name says.
    Named(&'static str),
    /// A publisher's avatar, WebP or JPEG.
    Avatar,
}

impl Kind {
    /// The type of `bytes`, when they are an image of this kind.
    fn sniff(self, bytes: &[u8]) -> Option<&'static str> {
        match self {
            Self::Named(kind) => is_kind(kind, bytes).then_some(kind),
            Self::Avatar => ["image/webp", "image/jpeg"]
                .into_iter()
                .find(|kind| is_kind(kind, bytes)),
        }
    }
}

fn kind_of(path: &str) -> Option<Kind> {
    if let Some(kind) = image_kind(path) {
        return Some(Kind::Named(kind));
    }
    avatar_publisher(path).map(|_| Kind::Avatar)
}

/// Whether `path` is where the store serves an icon or a screenshot.
pub(super) fn is_image_path(path: &str) -> bool {
    image_kind(path).is_some()
}

/// Whether `path` is where the store serves the avatar of the publisher `publisher`.
pub(super) fn is_avatar_path(path: &str, publisher: &str) -> bool {
    avatar_publisher(path) == Some(publisher)
}

/// The publisher whose avatar the store serves at `path`:
/// `/v1/store/publishers/{id}/avatar/{avatar id}`.
pub(crate) fn avatar_publisher(path: &str) -> Option<&str> {
    let rest = path.strip_prefix("/v1/store/publishers/")?;
    let (publisher, rest) = rest.split_once('/')?;
    let avatar = rest.strip_prefix("avatar/")?;
    (is_uuid(publisher) && is_uuid(avatar)).then_some(publisher)
}

/// The type of an image the store serves at `path`:
/// `/v1/store/plugins/{slug}/images/{version}/{build}/{path in the package}`.
fn image_kind(path: &str) -> Option<&'static str> {
    let rest = path.strip_prefix("/v1/store/plugins/")?;
    let mut parts = rest.splitn(5, '/');
    let (slug, images, version, build, file) = (
        parts.next()?,
        parts.next()?,
        parts.next()?,
        parts.next()?,
        parts.next()?,
    );
    let sound = is_slug(slug)
        && images == "images"
        && Version::parse(version).is_some()
        && is_build(build)
        && is_package_path(file);
    if !sound {
        return None;
    }
    match extension(file)?.as_str() {
        "png" => Some("image/png"),
        "svg" => Some("image/svg+xml"),
        "jpg" | "jpeg" => Some("image/jpeg"),
        "webp" => Some("image/webp"),
        _ => None,
    }
}

fn is_build(text: &str) -> bool {
    !text.starts_with('0')
        && text.bytes().all(|byte| byte.is_ascii_digit())
        && text
            .parse::<u32>()
            .is_ok_and(|build| (1..=i32::MAX.unsigned_abs()).contains(&build))
}

/// Whether `bytes` begin as an image of `kind` does.
fn is_kind(kind: &str, bytes: &[u8]) -> bool {
    match kind {
        "image/png" => bytes.starts_with(b"\x89PNG\r\n\x1a\n"),
        "image/jpeg" => bytes.starts_with(&[0xff, 0xd8, 0xff]),
        "image/webp" => bytes.len() >= 12 && bytes.starts_with(b"RIFF") && &bytes[8..12] == b"WEBP",
        "image/svg+xml" => std::str::from_utf8(bytes).is_ok_and(|text| {
            let text = text.trim_start_matches('\u{feff}').trim_start();
            text.starts_with('<') && text.contains("<svg")
        }),
        _ => false,
    }
}

fn data_url(kind: &str, bytes: &[u8]) -> PluginImage {
    PluginImage {
        data_url: format!("data:{kind};base64,{}", STANDARD.encode(bytes)),
    }
}

/// Keeps the newest images once there are many.
fn prune(folder: &Path) {
    let entries = match std::fs::read_dir(folder) {
        Ok(entries) => entries,
        Err(_) => return,
    };
    let mut files: Vec<(std::time::SystemTime, PathBuf)> = entries
        .filter_map(Result::ok)
        .filter_map(|entry| {
            let metadata = entry.metadata().ok()?;
            metadata.is_file().then(|| {
                (
                    metadata.modified().unwrap_or(std::time::UNIX_EPOCH),
                    entry.path(),
                )
            })
        })
        .collect();
    if files.len() <= MAX_KEPT {
        return;
    }
    files.sort();
    for (_, path) in files.iter().take(files.len() - KEEP) {
        if let Err(error) = std::fs::remove_file(path)
            && error.kind() != io::ErrorKind::NotFound
        {
            tracing::debug!(%error, "could not remove a store image");
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_the_stores_image_paths_are_asked_for() {
        let icon = "/v1/store/plugins/weather-helper/images/1.2.0/1/assets/icon.png";
        assert_eq!(image_kind(icon), Some("image/png"));
        assert_eq!(
            image_kind("/v1/store/plugins/weather-helper/images/1.2.0/12/assets/Shot.WEBP"),
            Some("image/webp")
        );
        for path in [
            "/v1/store/plugins/weather-helper/images/1.2.0/1/assets/icon.gif",
            "/v1/store/plugins/weather-helper/images/1.2.0/0/assets/icon.png",
            "/v1/store/plugins/weather-helper/images/1.2/1/assets/icon.png",
            "/v1/store/plugins/weather-helper/images/1.2.0/1/../icon.png",
            "/v1/store/plugins/Weather/images/1.2.0/1/assets/icon.png",
            "/v1/store/plugins/weather-helper/package",
            "/v1/store/plugins/weather-helper/images/1.2.0/1/assets/icon.png?x=1",
            "https://elsewhere.example/v1/store/plugins/weather-helper/images/1.2.0/1/a.png",
            "/v1/avatars/me",
        ] {
            assert_eq!(image_kind(path), None, "{path}");
        }
    }

    #[test]
    fn publishers_avatars_are_asked_for_by_their_own_paths() {
        let publisher = "b7d1e3c4-90ab-4c2d-8e6f-1a2b3c4d5e6f";
        let avatar =
            format!("/v1/store/publishers/{publisher}/avatar/9a8b7c6d-5e4f-4a3b-8c2d-1e0f9a8b7c6d");
        assert_eq!(kind_of(&avatar), Some(Kind::Avatar));
        assert!(is_avatar_path(&avatar, publisher));
        assert!(!is_avatar_path(
            &avatar,
            "0f8fad5b-d9cb-469f-a165-70867728950e"
        ));
        assert!(!is_image_path(&avatar));
        for path in [
            format!("/v1/store/publishers/{publisher}/avatar/"),
            format!("/v1/store/publishers/{publisher}/avatar/me"),
            format!("/v1/store/publishers/{publisher}/avatar/9A8B7C6D-5E4F-4A3B-8C2D-1E0F9A8B7C6D"),
            format!(
                "/v1/store/publishers/{publisher}/avatar/9a8b7c6d-5e4f-4a3b-8c2d-1e0f9a8b7c6d/x"
            ),
            format!(
                "/v1/store/publishers/{publisher}/avatar/9a8b7c6d-5e4f-4a3b-8c2d-1e0f9a8b7c6d?x=1"
            ),
            format!(
                "/v1/store/publishers/{publisher}/../avatar/9a8b7c6d-5e4f-4a3b-8c2d-1e0f9a8b7c6d"
            ),
            "/v1/store/publishers/sky/avatar/9a8b7c6d-5e4f-4a3b-8c2d-1e0f9a8b7c6d".to_owned(),
            "/v1/avatars/b7d1e3c4-90ab-4c2d-8e6f-1a2b3c4d5e6f".to_owned(),
        ] {
            assert_eq!(kind_of(&path), None, "{path}");
        }
        let webp = b"RIFF\0\0\0\0WEBPVP8 ";
        assert_eq!(Kind::Avatar.sniff(webp), Some("image/webp"));
        assert_eq!(
            Kind::Avatar.sniff(&[0xff, 0xd8, 0xff, 0xe0]),
            Some("image/jpeg")
        );
        assert_eq!(Kind::Avatar.sniff(b"\x89PNG\r\n\x1a\n"), None);
        assert_eq!(Kind::Avatar.sniff(b"<svg/>"), None);
        assert_eq!(Kind::Named("image/png").sniff(webp), None);
    }

    #[test]
    fn images_are_what_their_names_say() {
        assert!(is_kind("image/png", b"\x89PNG\r\n\x1a\nrest"));
        assert!(!is_kind("image/png", b"<svg"));
        assert!(is_kind("image/jpeg", &[0xff, 0xd8, 0xff, 0xe0]));
        assert!(is_kind("image/webp", b"RIFF\0\0\0\0WEBPVP8 "));
        assert!(is_kind(
            "image/svg+xml",
            b"\xef\xbb\xbf <?xml version=\"1.0\"?><svg/>"
        ));
        assert!(!is_kind("image/svg+xml", b"GIF89a<svg"));
        assert!(!is_kind("image/svg+xml", b"<svg \xff>"));
        let url = data_url("image/png", b"\x89PNG\r\n\x1a\n").data_url;
        assert_eq!(url, "data:image/png;base64,iVBORw0KGgo=");
    }

    #[test]
    fn many_images_leave_the_newest() {
        let folder = tempfile::tempdir().unwrap();
        for at in 0..=MAX_KEPT {
            std::fs::write(folder.path().join(format!("{at:04}")), b"x").unwrap();
        }
        prune(folder.path());
        assert_eq!(std::fs::read_dir(folder.path()).unwrap().count(), KEEP);
    }
}
