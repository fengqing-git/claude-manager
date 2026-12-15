//! The developer's links and picture, shown by their name on the store's plugin pages.
//! 「設定 › 開發者」 and `cm-plugins`' tools change them through the same checks: a link is
//! `https://` on a domain name, checked as the store checks it before anything is sent; a picture
//! is read here from a path, and only a PNG, JPEG or WebP the store takes leaves this computer.

use std::io::Cursor;
use std::path::Path;

use cm_proto::{
    ApiError, DeveloperProfile, DeveloperProfileState, ErrorCode, MAX_DEVELOPER_AVATAR_BYTES,
    MAX_DEVELOPER_AVATAR_SIDE, MAX_DEVELOPER_LINK_CHARS, PublisherTier, StoreDeveloper,
    UpdateDeveloperProfile,
};
use image::{ImageFormat, ImageReader};
use serde::Deserialize;
use serde_json::{Map, Value, json};
use tokio::io::AsyncReadExt;
use url::{Host, Url};

use super::account::{invalid, read, refused};
use super::api::{Request, StoreApi};
use crate::app_store::{avatar_publisher, is_hidden, publisher_link};

const ME: &str = "/v1/developer/me";
pub(crate) const PROFILE: &str = "/v1/developer/profile";
pub(crate) const AVATAR: &str = "/v1/developer/avatar";

/// The links of a profile, as the store names them.
pub(crate) const LINKS: [&str; 3] = ["website", "support", "privacy"];

/// What becomes of one link.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum LinkChange {
    Remove,
    Set(String),
}

/// What `text` asks of the link `field`: nothing but spaces takes it off, anything else must be
/// a link the store takes.
pub(crate) fn change(field: &str, text: &str) -> Result<LinkChange, ApiError> {
    let text = text.trim();
    if text.is_empty() {
        return Ok(LinkChange::Remove);
    }
    link(field, text).map(LinkChange::Set)
}

/// A link as the store keeps it: `https://` on a domain name (no IP address, no `localhost`),
/// without a user or password, spaces or hidden characters, at most
/// [`MAX_DEVELOPER_LINK_CHARS`] as given and as written the standard way.
pub(crate) fn link(field: &str, text: &str) -> Result<String, ApiError> {
    let too_long = |text: &str| text.chars().count() > MAX_DEVELOPER_LINK_CHARS;
    if too_long(text) || text.chars().any(|c| c.is_whitespace() || is_hidden(c)) {
        return Err(invalid(field));
    }
    let url = Url::parse(text).map_err(|_| invalid(field))?;
    let on_a_domain = match url.host() {
        Some(Host::Domain(domain)) => {
            domain.contains('.')
                && !domain.ends_with('.')
                && domain != "localhost"
                && !domain.ends_with(".localhost")
        }
        _ => false,
    };
    let written = url.to_string();
    if url.scheme() != "https"
        || !on_a_domain
        || !url.username().is_empty()
        || url.password().is_some()
        || too_long(&written)
    {
        return Err(invalid(field));
    }
    Ok(written)
}

/// The body of `PATCH /v1/developer/profile`: a link left out stays, `null` takes it off.
pub(crate) fn links_body(changes: &[(&str, LinkChange)]) -> Value {
    let body: Map<String, Value> = changes
        .iter()
        .map(|(field, change)| {
            let value = match change {
                LinkChange::Remove => Value::Null,
                LinkChange::Set(link) => json!(link),
            };
            ((*field).to_owned(), value)
        })
        .collect();
    Value::Object(body)
}

/// A picture read from this computer, as the store takes it.
pub(crate) struct Picture {
    pub(crate) bytes: Vec<u8>,
    pub(crate) content_type: &'static str,
}

/// Why a file can't be the developer's picture.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum PictureProblem {
    /// Missing, a folder, or not ours to read.
    Unreadable,
    TooLarge,
    /// Not a PNG, JPEG or WebP, or not one that can be read.
    NotPicture,
    /// Wider or taller than the store takes.
    TooWide,
}

impl PictureProblem {
    /// As the app's methods answer it; `file` is the path as it was given.
    pub(crate) fn error(self, file: &str) -> ApiError {
        let (reason, message) = match self {
            Self::Unreadable => return ApiError::not_found("file", file),
            Self::TooLarge => ("tooLarge", "the picture is larger than 5 MB"),
            Self::NotPicture => ("notPicture", "the file is not a PNG, JPEG or WebP picture"),
            Self::TooWide => ("tooWide", "the picture is larger than 8192 × 8192 pixels"),
        };
        ApiError::new(ErrorCode::AvatarInvalid, message).with_param("reason", reason)
    }
}

/// The picture at `file`, when the store would take it: read whole, at most
/// [`MAX_DEVELOPER_AVATAR_BYTES`], its kind told by its first bytes and its size by its header.
pub(crate) async fn picture(file: &Path) -> Result<Picture, PictureProblem> {
    let metadata = tokio::fs::metadata(file)
        .await
        .map_err(|_| PictureProblem::Unreadable)?;
    if !metadata.is_file() {
        return Err(PictureProblem::Unreadable);
    }
    if metadata.len() > MAX_DEVELOPER_AVATAR_BYTES {
        return Err(PictureProblem::TooLarge);
    }
    let opened = tokio::fs::File::open(file)
        .await
        .map_err(|_| PictureProblem::Unreadable)?;
    let mut bytes = Vec::with_capacity(usize::try_from(metadata.len()).unwrap_or_default());
    // The file may grow after it was measured.
    opened
        .take(MAX_DEVELOPER_AVATAR_BYTES + 1)
        .read_to_end(&mut bytes)
        .await
        .map_err(|_| PictureProblem::Unreadable)?;
    if bytes.len() as u64 > MAX_DEVELOPER_AVATAR_BYTES {
        return Err(PictureProblem::TooLarge);
    }
    let (format, content_type) = match image::guess_format(&bytes) {
        Ok(ImageFormat::Png) => (ImageFormat::Png, "image/png"),
        Ok(ImageFormat::Jpeg) => (ImageFormat::Jpeg, "image/jpeg"),
        Ok(ImageFormat::WebP) => (ImageFormat::WebP, "image/webp"),
        _ => return Err(PictureProblem::NotPicture),
    };
    let (width, height) = ImageReader::with_format(Cursor::new(&bytes), format)
        .into_dimensions()
        .map_err(|_| PictureProblem::NotPicture)?;
    if width == 0 || height == 0 {
        return Err(PictureProblem::NotPicture);
    }
    if width > MAX_DEVELOPER_AVATAR_SIDE || height > MAX_DEVELOPER_AVATAR_SIDE {
        return Err(PictureProblem::TooWide);
    }
    Ok(Picture {
        bytes,
        content_type,
    })
}

/// `developer.profile`.
pub(crate) async fn profile(api: &dyn StoreApi) -> Result<DeveloperProfileState, ApiError> {
    #[derive(Deserialize)]
    struct Me {
        id: String,
        name: String,
        tier: PublisherTier,
        state: String,
        #[serde(default)]
        profile: Value,
    }
    let answer = api
        .send(Request::Get(ME.into()))
        .await
        .map_err(|refusal| refused(&refusal, None))?;
    let me: Me = read(answer)?;
    let profile = profile_of(&me.profile, Some(me.id.as_str()));
    Ok(DeveloperProfileState {
        developer: StoreDeveloper {
            id: me.id,
            name: me.name,
            tier: me.tier,
            // Anything but active counts as suspended, as developer mode reads it.
            suspended: me.state != "active",
        },
        profile,
    })
}

/// `developer.updateProfile`.
pub(crate) async fn update(
    api: &dyn StoreApi,
    params: UpdateDeveloperProfile,
) -> Result<DeveloperProfile, ApiError> {
    let given = [
        ("website", params.website),
        ("support", params.support),
        ("privacy", params.privacy),
    ];
    let mut changes = Vec::new();
    for (field, text) in given {
        if let Some(text) = text {
            changes.push((field, change(field, &text)?));
        }
    }
    let answer = api
        .send(Request::Patch(PROFILE.into(), links_body(&changes)))
        .await
        .map_err(|refusal| refused(&refusal, None))?;
    Ok(profile_of(&answer, None))
}

/// `developer.setAvatar`: `file` must be a whole path on this computer.
pub(crate) async fn set_avatar(
    api: &dyn StoreApi,
    file: &str,
) -> Result<DeveloperProfile, ApiError> {
    if file.is_empty() || !Path::new(file).is_absolute() {
        return Err(invalid("file"));
    }
    let picture = picture(Path::new(file))
        .await
        .map_err(|problem| problem.error(file))?;
    let answer = api
        .send(Request::PutBytes {
            path: AVATAR.into(),
            bytes: picture.bytes,
            content_type: picture.content_type,
        })
        .await
        .map_err(|refusal| refused(&refusal, None))?;
    Ok(profile_of(&answer, None))
}

/// `developer.removeAvatar`.
pub(crate) async fn remove_avatar(api: &dyn StoreApi) -> Result<DeveloperProfile, ApiError> {
    let answer = api
        .send(Request::Delete(AVATAR.into()))
        .await
        .map_err(|refusal| refused(&refusal, None))?;
    Ok(profile_of(&answer, None))
}

/// The store's profile as the app shows it: the links the store's plugin pages would show, and
/// the picture only at the store's own path for it (of `developer`, when known).
fn profile_of(answer: &Value, developer: Option<&str>) -> DeveloperProfile {
    let avatar = answer["avatar"].as_str().filter(|path| {
        avatar_publisher(path).is_some_and(|owner| developer.is_none_or(|id| id == owner))
    });
    DeveloperProfile {
        website: publisher_link(&answer["website"]),
        support: publisher_link(&answer["support"]),
        privacy: publisher_link(&answer["privacy"]),
        avatar: avatar.map(str::to_owned),
    }
}

#[cfg(test)]
#[path = "profile_tests.rs"]
mod tests;
