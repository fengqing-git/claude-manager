//! Files of an installed plugin the app shows: the files of its pages (`plugin.uiFile`, for
//! the app's shell to serve them) and its icon (`plugin.icon`). Only files of the release that
//! runs and that its signed document lists, read without following links and checked against
//! the document again on every read.

use std::fs::File;
use std::io::{self, Read};
use std::path::{Component, Path};

use base64::Engine as _;
use base64::engine::general_purpose::STANDARD;
use cm_proto::{ApiError, MAX_PLUGIN_UI_FILE_BYTES, PluginImage, PluginUiFile};
use sha2::{Digest, Sha256};

use super::names::is_package_path;
use super::prepare::blocking;
use super::service::{Installer, not_installed};
use super::unpack::hex;

/// The web resources a plugin's pages are made of, by extension.
const PAGE_TYPES: &[(&str, &str)] = &[
    ("html", "text/html; charset=utf-8"),
    ("css", "text/css; charset=utf-8"),
    ("js", "text/javascript; charset=utf-8"),
    ("mjs", "text/javascript; charset=utf-8"),
    ("json", "application/json"),
    ("png", "image/png"),
    ("jpg", "image/jpeg"),
    ("jpeg", "image/jpeg"),
    ("webp", "image/webp"),
    ("svg", "image/svg+xml"),
    ("woff2", "font/woff2"),
];
/// What an icon may be.
const ICON_TYPES: &[(&str, &str)] = &[("png", "image/png"), ("svg", "image/svg+xml")];

impl Installer {
    /// A file under `ui/` of the release of `slug` that is turned on. Anything else, including
    /// a plugin that is not installed, is `not_found` with `what` `file`.
    pub(crate) async fn ui_file(&self, slug: &str, path: &str) -> Result<PluginUiFile, ApiError> {
        let missing = || ApiError::not_found("file", path);
        if !path.starts_with("ui/") || !is_package_path(path) {
            return Err(missing());
        }
        let content_type = type_of(path, PAGE_TYPES).ok_or_else(missing)?;
        let record = self
            .read(|state| state.by_slug(slug).cloned())
            .filter(|record| {
                record.enabled && record.purged.is_none() && self.source_allows(record)
            })
            .ok_or_else(missing)?;
        if self
            .block_of(&record, &record.current.version.to_string())
            .is_some()
        {
            return Err(missing());
        }
        let loaded = self
            .loaded(&record.id)
            .filter(|loaded| loaded.release == record.current)
            .ok_or_else(missing)?;
        let listed = loaded
            .document
            .files
            .iter()
            .find(|file| file.path == path)
            .filter(|file| file.size <= MAX_PLUGIN_UI_FILE_BYTES)
            .ok_or_else(missing)?;
        let folder = self.layout.release(&record.id, loaded.release);
        let (relative, size, sha256) = (path.to_owned(), listed.size, listed.sha256.clone());
        let bytes = blocking(move || {
            read_listed(&folder, &relative, size, &sha256).map_err(|error| {
                tracing::warn!(%error, file = %relative, "a plugin's file is not as it was installed");
                ApiError::not_found("file", &relative)
            })
        })
        .await?;
        Ok(PluginUiFile {
            content_type: content_type.to_owned(),
            base64: STANDARD.encode(bytes),
        })
    }

    /// The icon of the installed plugin `id`, as a `data:` URL.
    pub(crate) async fn icon(&self, id: &str) -> Result<PluginImage, ApiError> {
        let record = self
            .read(|state| state.record(id).cloned())
            .ok_or_else(|| not_installed(id))?;
        let missing = || ApiError::not_found("image", id);
        let loaded = self.loaded(&record.id).ok_or_else(missing)?;
        let icon = loaded.manifest.icon.clone();
        let content_type = type_of(&icon, ICON_TYPES).ok_or_else(missing)?;
        let listed = loaded
            .document
            .files
            .iter()
            .find(|file| file.path == icon)
            .filter(|file| file.size <= MAX_PLUGIN_UI_FILE_BYTES)
            .ok_or_else(missing)?;
        let folder = self.layout.release(&record.id, loaded.release);
        let (size, sha256) = (listed.size, listed.sha256.clone());
        let bytes = blocking(move || {
            read_listed(&folder, &icon, size, &sha256)
                .map_err(|_| ApiError::not_found("image", &icon))
        })
        .await?;
        Ok(PluginImage {
            data_url: format!("data:{content_type};base64,{}", STANDARD.encode(bytes)),
        })
    }
}

fn type_of(path: &str, types: &[(&str, &'static str)]) -> Option<&'static str> {
    let (_, extension) = path.rsplit_once('.')?;
    types
        .iter()
        .find(|(known, _)| known.eq_ignore_ascii_case(extension))
        .map(|(_, content_type)| *content_type)
}

/// Reads `relative` under `folder` when no part of the way is a link and the file is exactly
/// the `size` bytes with `sha256` that the signed document lists.
pub(crate) fn read_listed(
    folder: &Path,
    relative: &str,
    size: u64,
    sha256: &str,
) -> io::Result<Vec<u8>> {
    let mut at = folder.to_path_buf();
    let components: Vec<Component<'_>> = Path::new(relative).components().collect();
    for (index, component) in components.iter().enumerate() {
        let Component::Normal(part) = component else {
            return Err(io::Error::other("not a plain path"));
        };
        at.push(part);
        if index + 1 < components.len() {
            let metadata = std::fs::symlink_metadata(&at)?;
            if !metadata.is_dir() || is_link(&metadata) {
                return Err(io::Error::other("a folder on the way is a link"));
            }
        }
    }
    let file = open_plain(&at)?;
    let mut bytes = Vec::with_capacity(usize::try_from(size).unwrap_or(0));
    file.take(size.saturating_add(1)).read_to_end(&mut bytes)?;
    if u64::try_from(bytes.len()).ok() != Some(size) || hex(&Sha256::digest(&bytes)) != sha256 {
        return Err(io::Error::other("the file differs from its signed hash"));
    }
    Ok(bytes)
}

/// Opens a regular file that is not a link.
fn open_plain(path: &Path) -> io::Result<File> {
    let mut options = File::options();
    options.read(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.custom_flags(libc::O_NOFOLLOW);
    }
    #[cfg(windows)]
    {
        use std::os::windows::fs::OpenOptionsExt;
        /// `FILE_FLAG_OPEN_REPARSE_POINT`: the link itself, not where it leads.
        const OPEN_REPARSE_POINT: u32 = 0x0020_0000;
        options.custom_flags(OPEN_REPARSE_POINT);
    }
    let file = options.open(path)?;
    let metadata = file.metadata()?;
    if !metadata.is_file() || is_link(&metadata) {
        return Err(io::Error::other("not a regular file"));
    }
    Ok(file)
}

fn is_link(metadata: &std::fs::Metadata) -> bool {
    #[cfg(windows)]
    {
        use std::os::windows::fs::MetadataExt;
        /// `FILE_ATTRIBUTE_REPARSE_POINT`.
        const REPARSE_POINT: u32 = 0x400;
        if metadata.file_attributes() & REPARSE_POINT != 0 {
            return true;
        }
    }
    metadata.file_type().is_symlink()
}

#[cfg(test)]
#[path = "files_tests.rs"]
mod tests;
