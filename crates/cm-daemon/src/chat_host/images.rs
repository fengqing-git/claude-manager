//! Pictures in a held chat's drafts and waiting messages, in `<data>/chats/<host>/images/` as
//! `<id>.<kind>`: kept as they were given, after their first bytes showed a PNG, JPEG, GIF or
//! WebP image, within the limits of `cm_proto`. Blocking, except [`decode`].

use std::fs;
use std::io::{self, Read};
use std::path::{Path, PathBuf};

use base64::Engine;
use base64::engine::general_purpose::STANDARD;
use cm_proto::{
    ApiError, MAX_CHAT_HOST_IMAGE_BYTES, MAX_CHAT_HOST_IMAGES, MAX_CHAT_IMAGE_BYTES,
    MAX_CHAT_IMAGES_BYTES,
};

use super::limits;
use super::store::replace_file;

const FOLDER: &str = "images";

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Kind {
    Png,
    Jpeg,
    Gif,
    Webp,
}

const KINDS: [Kind; 4] = [Kind::Png, Kind::Jpeg, Kind::Gif, Kind::Webp];

impl Kind {
    /// What the first bytes say.
    pub(crate) fn sniff(bytes: &[u8]) -> Option<Self> {
        if bytes.starts_with(b"\x89PNG\r\n\x1a\n") {
            Some(Self::Png)
        } else if bytes.starts_with(b"\xff\xd8\xff") {
            Some(Self::Jpeg)
        } else if bytes.starts_with(b"GIF87a") || bytes.starts_with(b"GIF89a") {
            Some(Self::Gif)
        } else if bytes.len() >= 12 && bytes.starts_with(b"RIFF") && &bytes[8..12] == b"WEBP" {
            Some(Self::Webp)
        } else {
            None
        }
    }

    pub(crate) fn media_type(self) -> &'static str {
        match self {
            Self::Png => "image/png",
            Self::Jpeg => "image/jpeg",
            Self::Gif => "image/gif",
            Self::Webp => "image/webp",
        }
    }

    fn extension(self) -> &'static str {
        match self {
            Self::Png => "png",
            Self::Jpeg => "jpg",
            Self::Gif => "gif",
            Self::Webp => "webp",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct StoredImage {
    pub(crate) id: String,
    pub(crate) kind: Kind,
    pub(crate) bytes: u64,
}

impl StoredImage {
    fn file_name(&self) -> String {
        format!("{}.{}", self.id, self.kind.extension())
    }
}

/// The bytes of an image a client sent in base64, and what kind it is.
pub(crate) fn decode(data: &str) -> Result<(Vec<u8>, Kind), ApiError> {
    let refused =
        || ApiError::invalid_request("send a PNG, JPEG, GIF or WebP image of up to 8 MiB");
    if data.is_empty() || data.len() > MAX_CHAT_IMAGE_BYTES.div_ceil(3) * 4 {
        return Err(refused());
    }
    let bytes = STANDARD.decode(data).map_err(|_| refused())?;
    if bytes.len() > MAX_CHAT_IMAGE_BYTES {
        return Err(refused());
    }
    let kind = Kind::sniff(&bytes).ok_or_else(refused)?;
    Ok((bytes, kind))
}

/// Whether one more image of `bytes` fits beside `host`'s and every host's (`all_bytes`).
pub(crate) fn fits(host: &[StoredImage], all_bytes: u64, bytes: u64) -> Result<(), ApiError> {
    let host_bytes: u64 = host.iter().map(|image| image.bytes).sum();
    if host.len() >= MAX_CHAT_HOST_IMAGES {
        return Err(ApiError::invalid_request(format!(
            "a chat keeps at most {MAX_CHAT_HOST_IMAGES} images"
        )));
    }
    if host_bytes + bytes > MAX_CHAT_HOST_IMAGE_BYTES as u64 {
        return Err(ApiError::invalid_request(
            "a chat's images take at most 64 MiB",
        ));
    }
    if all_bytes + bytes > MAX_CHAT_IMAGES_BYTES as u64 {
        return Err(ApiError::invalid_request(
            "chats' images take at most 256 MiB together",
        ));
    }
    Ok(())
}

pub(crate) fn folder(host_folder: &Path) -> PathBuf {
    host_folder.join(FOLDER)
}

/// Keeps a new image in the host's folder, which exists.
pub(crate) fn write(host_folder: &Path, bytes: &[u8], kind: Kind) -> io::Result<StoredImage> {
    let folder = folder(host_folder);
    cm_platform::create_private_dir(&folder).map_err(io::Error::other)?;
    let image = StoredImage {
        id: limits::new_id(),
        kind,
        bytes: bytes.len() as u64,
    };
    replace_file(&folder, &image.file_name(), bytes)?;
    Ok(image)
}

pub(crate) fn read(host_folder: &Path, image: &StoredImage) -> io::Result<Vec<u8>> {
    let file = cm_platform::open_without_links(&folder(host_folder).join(image.file_name()))?;
    let mut bytes = Vec::new();
    file.take(MAX_CHAT_IMAGE_BYTES as u64 + 1)
        .read_to_end(&mut bytes)?;
    if bytes.len() > MAX_CHAT_IMAGE_BYTES || Kind::sniff(&bytes) != Some(image.kind) {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "the image is not the one kept",
        ));
    }
    Ok(bytes)
}

pub(crate) fn remove(host_folder: &Path, image: &StoredImage) -> io::Result<()> {
    match fs::remove_file(folder(host_folder).join(image.file_name())) {
        Err(error) if error.kind() != io::ErrorKind::NotFound => Err(error),
        _ => Ok(()),
    }
}

/// The images a host kept, as their names and sizes say.
pub(crate) fn scan(host_folder: &Path) -> Vec<StoredImage> {
    let Ok(entries) = fs::read_dir(folder(host_folder)) else {
        return Vec::new();
    };
    let mut images: Vec<StoredImage> = entries
        .filter_map(Result::ok)
        .filter_map(|entry| {
            let metadata = entry.metadata().ok().filter(fs::Metadata::is_file)?;
            let name = entry.file_name().to_string_lossy().into_owned();
            let (id, extension) = name.split_once('.')?;
            let kind = KINDS
                .into_iter()
                .find(|kind| kind.extension() == extension)?;
            let is_kept = limits::is_id(id) && metadata.len() <= MAX_CHAT_IMAGE_BYTES as u64;
            is_kept.then(|| StoredImage {
                id: id.to_owned(),
                kind,
                bytes: metadata.len(),
            })
        })
        .collect();
    images.sort_by(|a, b| a.id.cmp(&b.id));
    images.truncate(MAX_CHAT_HOST_IMAGES);
    images
}

#[cfg(test)]
mod tests {
    use super::*;

    const PNG: &[u8] = b"\x89PNG\r\n\x1a\n\0\0\0\rIHDR";

    #[test]
    fn only_the_four_kinds_are_taken_by_their_first_bytes() {
        assert_eq!(Kind::sniff(PNG), Some(Kind::Png));
        assert_eq!(Kind::sniff(b"\xff\xd8\xff\xe0"), Some(Kind::Jpeg));
        assert_eq!(Kind::sniff(b"GIF89a.."), Some(Kind::Gif));
        assert_eq!(Kind::sniff(b"RIFF\0\0\0\0WEBPVP8 "), Some(Kind::Webp));
        for refused in [&b"RIFF\0\0\0\0WAVE"[..], b"<svg", b"", b"%PDF-1.7"] {
            assert_eq!(Kind::sniff(refused), None);
        }
        let svg = STANDARD.encode(b"<svg xmlns='http://www.w3.org/2000/svg'/>");
        assert!(decode(&svg).is_err());
        assert!(decode("not base64!").is_err());
        let (bytes, kind) = decode(&STANDARD.encode(PNG)).unwrap();
        assert_eq!((bytes.as_slice(), kind), (PNG, Kind::Png));
    }

    #[test]
    fn images_past_the_limits_are_refused() {
        let too_big = STANDARD.encode(vec![0u8; MAX_CHAT_IMAGE_BYTES + 1]);
        assert!(decode(&too_big).is_err());
        let image = |bytes| StoredImage {
            id: limits::new_id(),
            kind: Kind::Png,
            bytes,
        };
        let full: Vec<_> = (0..MAX_CHAT_HOST_IMAGES).map(|_| image(1)).collect();
        assert!(fits(&full, 0, 1).is_err());
        assert!(fits(&full[1..], 0, 1).is_ok());
        let heavy = vec![image(MAX_CHAT_HOST_IMAGE_BYTES as u64)];
        assert!(fits(&heavy, 0, 1).is_err());
        assert!(fits(&[], MAX_CHAT_IMAGES_BYTES as u64, 1).is_err());
    }

    #[test]
    fn kept_images_come_back_as_they_were() {
        let dir = tempfile::TempDir::new().unwrap();
        let image = write(dir.path(), PNG, Kind::Png).unwrap();
        assert_eq!(read(dir.path(), &image).unwrap(), PNG);
        std::fs::write(folder(dir.path()).join("not-an-image.txt"), b"x").unwrap();
        assert_eq!(scan(dir.path()), std::slice::from_ref(&image));
        remove(dir.path(), &image).unwrap();
        remove(dir.path(), &image).unwrap();
        assert!(scan(dir.path()).is_empty());
    }
}
