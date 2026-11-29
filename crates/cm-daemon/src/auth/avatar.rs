//! Profile pictures: checking what the person chose before it goes to the server, and the
//! server's picture as a `data:` URL the app can show, kept in `<cache>/auth`.

use std::path::Path;

use base64::Engine;
use base64::engine::general_purpose::STANDARD;
use cm_proto::{ApiError, ErrorCode};
use serde::{Deserialize, Serialize};

use super::files;

/// What the server takes (api.md §1.2).
pub(crate) const MAX_UPLOAD: usize = 5 * 1024 * 1024;
/// What the server sends back, re-encoded, at most.
pub(crate) const MAX_PICTURE: usize = 256 * 1024;

/// A picture, recognized by its first bytes.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Format {
    Png,
    Jpeg,
    Webp,
}

impl Format {
    pub(crate) fn of(bytes: &[u8]) -> Option<Self> {
        if bytes.starts_with(b"\x89PNG\r\n\x1a\n") {
            Some(Self::Png)
        } else if bytes.starts_with(&[0xff, 0xd8, 0xff]) {
            Some(Self::Jpeg)
        } else if bytes.len() >= 12 && &bytes[..4] == b"RIFF" && &bytes[8..12] == b"WEBP" {
            Some(Self::Webp)
        } else {
            None
        }
    }

    pub(crate) fn from_mime(mime: &str) -> Option<Self> {
        match mime.trim().to_ascii_lowercase().as_str() {
            "image/png" => Some(Self::Png),
            "image/jpeg" | "image/jpg" => Some(Self::Jpeg),
            "image/webp" => Some(Self::Webp),
            _ => None,
        }
    }

    pub(crate) fn mime(self) -> &'static str {
        match self {
            Self::Png => "image/png",
            Self::Jpeg => "image/jpeg",
            Self::Webp => "image/webp",
        }
    }
}

/// The chosen picture as `profile.setAvatar` gives it: base64 of a PNG, JPEG or WebP file.
pub(crate) fn upload(image: &str, mime: &str) -> Result<(Vec<u8>, Format), ApiError> {
    let invalid = |message: &str| ApiError::new(ErrorCode::AvatarInvalid, message.to_owned());
    if image.len() > MAX_UPLOAD.div_ceil(3) * 4 + 4 {
        return Err(invalid("the picture is larger than 5 MB"));
    }
    let bytes = STANDARD
        .decode(image.trim())
        .map_err(|_| invalid("the picture is not base64"))?;
    if bytes.is_empty() || bytes.len() > MAX_UPLOAD {
        return Err(invalid("the picture is empty or larger than 5 MB"));
    }
    let format = Format::of(&bytes).ok_or_else(|| invalid("not a PNG, JPEG or WebP picture"))?;
    if Format::from_mime(mime) != Some(format) {
        return Err(invalid("the picture is not of the type it claims"));
    }
    Ok((bytes, format))
}

/// The server's picture as a `data:` URL, if it is a small picture of a known type.
pub(crate) fn data_url(bytes: &[u8], content_type: Option<&str>) -> Option<String> {
    if bytes.len() > MAX_PICTURE {
        return None;
    }
    let format = Format::of(bytes)?;
    if content_type.is_some_and(|claimed| Format::from_mime(claimed) != Some(format)) {
        return None;
    }
    Some(format!(
        "data:{};base64,{}",
        format.mime(),
        STANDARD.encode(bytes)
    ))
}

/// The cached picture of whoever is signed in.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct Cached {
    pub(crate) id: String,
    pub(crate) data_url: String,
}

pub(crate) fn load(path: &Path) -> Option<Cached> {
    let bytes = files::read(path, (MAX_PICTURE * 2) as u64).ok()??;
    let cached: Cached = serde_json::from_slice(&bytes).ok()?;
    cached.data_url.starts_with("data:image/").then_some(cached)
}

pub(crate) fn save(path: &Path, cached: &Cached) {
    let result = serde_json::to_vec(cached)
        .map_err(std::io::Error::other)
        .and_then(|bytes| files::write(path, &bytes));
    if let Err(error) = result {
        tracing::warn!(%error, "could not keep the profile picture");
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const PNG: &[u8] = b"\x89PNG\r\n\x1a\n\0\0\0\rIHDR";

    #[test]
    fn checks_uploads_by_their_bytes() {
        let encoded = STANDARD.encode(PNG);
        assert_eq!(upload(&encoded, "image/png").unwrap().1, Format::Png);
        assert_eq!(
            upload(&encoded, "image/jpeg").unwrap_err().code,
            ErrorCode::AvatarInvalid
        );
        assert!(upload("%%%", "image/png").is_err());
        assert!(upload(&STANDARD.encode(b"GIF89a"), "image/gif").is_err());
        let huge = "A".repeat(MAX_UPLOAD / 3 * 4 + 400);
        assert!(upload(&huge, "image/png").is_err());
    }

    #[test]
    fn makes_data_urls_of_small_known_pictures() {
        let webp = b"RIFF\0\0\0\0WEBPVP8 ";
        assert!(
            data_url(webp, Some("image/webp"))
                .unwrap()
                .starts_with("data:image/webp;base64,")
        );
        assert_eq!(data_url(webp, Some("image/png")), None);
        assert_eq!(data_url(b"<svg>", None), None);
        assert_eq!(data_url(&vec![0xff; MAX_PICTURE + 1], None), None);
    }
}
