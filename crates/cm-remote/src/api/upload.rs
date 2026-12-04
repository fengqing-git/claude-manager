//! An image for a message goes up in parts, never as one message: `image.begin` with its size
//! and type, `image.part`s that each say where they start and hash everything up to their end,
//! and `image.finish`, which answers with the id a `send` or `chat.start` names.

use std::fmt;

use base64::Engine as _;
use base64::engine::general_purpose::STANDARD;
use cm_chat_proto::{ImageType, InstanceId};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

use super::crew::{BeginCrewImage, CrewImageFor, FinishCrewImage};
use super::error::ApiError;
use super::limits::{IMAGE_PART_BYTES, MAX_IMAGE_BYTES};
use crate::redact::Length;

/// `image.begin`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct BeginImage {
    pub account: InstanceId,
    pub media_type: ImageType,
    /// The whole image's size, 1 to [`MAX_IMAGE_BYTES`].
    pub bytes: u32,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ImageUpload {
    pub upload: String,
    /// The most bytes one part may hold.
    pub part_bytes: u32,
}

impl ImageUpload {
    /// The part size to send, never above what this version takes.
    pub fn part_len(&self) -> usize {
        match usize::try_from(self.part_bytes) {
            Ok(0) | Err(_) => IMAGE_PART_BYTES,
            Ok(len) => len.min(IMAGE_PART_BYTES),
        }
    }
}

/// `image.part`: the bytes from `offset`, as base64, and the [`running_hash`] of every byte of
/// the image up to this part's end. `Debug` gives the data's length.
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct ImagePart {
    pub upload: String,
    pub offset: u32,
    pub data: String,
    pub sha256: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PartReceived {
    /// The bytes the upload holds now: where the next part starts.
    pub received: u32,
}

/// `image.finish`: every part is there. The answer is the chat contract's.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct FinishImage {
    pub upload: String,
}

/// `image.cancel`: the phone gives an upload up.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct CancelImage {
    pub upload: String,
}

/// A whole upload, checked against its hashes and its type, for the computer to keep. `Debug`
/// gives its length.
#[derive(Clone, PartialEq, Eq)]
pub struct UploadedImage {
    pub account: InstanceId,
    pub media_type: ImageType,
    pub bytes: Vec<u8>,
}

/// A whole upload for 協作, as [`UploadedImage`]. `Debug` gives its length.
#[derive(Clone, PartialEq, Eq)]
pub struct UploadedCrewImage {
    pub owner: CrewImageFor,
    pub media_type: ImageType,
    pub bytes: Vec<u8>,
}

impl fmt::Debug for UploadedCrewImage {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("UploadedCrewImage")
            .field("owner", &self.owner)
            .field("media_type", &self.media_type)
            .field("bytes", &Length(self.bytes.len()))
            .finish()
    }
}

impl fmt::Debug for ImagePart {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("ImagePart")
            .field("upload", &self.upload)
            .field("offset", &self.offset)
            .field("data", &Length(self.data.len()))
            .finish_non_exhaustive()
    }
}

impl fmt::Debug for UploadedImage {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("UploadedImage")
            .field("account", &self.account)
            .field("media_type", &self.media_type)
            .field("bytes", &Length(self.bytes.len()))
            .finish()
    }
}

impl fmt::Debug for OutgoingImage {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("OutgoingImage")
            .field("account", &self.account)
            .field("image", &self.image)
            .finish()
    }
}

impl fmt::Debug for ImageBytes {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("ImageBytes")
            .field("media_type", &self.media_type)
            .field("data", &Length(self.data.len()))
            .finish()
    }
}

/// SHA-256 in lower-case hex.
pub fn running_hash(bytes: &[u8]) -> String {
    hex(&Sha256::digest(bytes))
}

pub(crate) fn hex(bytes: &[u8]) -> String {
    const DIGITS: &[u8; 16] = b"0123456789abcdef";
    let mut text = String::with_capacity(bytes.len() * 2);
    for byte in bytes {
        text.push(char::from(DIGITS[usize::from(byte >> 4)]));
        text.push(char::from(DIGITS[usize::from(byte & 0x0f)]));
    }
    text
}

/// Whether `bytes` start as an image of `media_type` does.
pub(crate) fn has_signature(media_type: ImageType, bytes: &[u8]) -> bool {
    match media_type {
        ImageType::Png => bytes.starts_with(b"\x89PNG\r\n\x1a\n"),
        ImageType::Jpeg => bytes.starts_with(b"\xff\xd8\xff"),
        ImageType::Gif => bytes.starts_with(b"GIF87a") || bytes.starts_with(b"GIF89a"),
        ImageType::Webp => {
            bytes.len() >= 12 && bytes.starts_with(b"RIFF") && &bytes[8..12] == b"WEBP"
        }
        ImageType::Unknown => false,
    }
}

/// The phone's side of an upload: an image, and the requests that carry it. `Debug` gives its
/// length.
#[derive(Clone, PartialEq, Eq)]
pub struct OutgoingImage {
    account: InstanceId,
    image: ImageBytes,
}

/// [`OutgoingImage`] for 協作.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct OutgoingCrewImage {
    owner: CrewImageFor,
    image: ImageBytes,
}

#[derive(Clone, PartialEq, Eq)]
struct ImageBytes {
    media_type: ImageType,
    data: Vec<u8>,
}

impl ImageBytes {
    /// Refuses what the computer would: an empty or oversized image, or one whose bytes are not
    /// of its type.
    fn new(media_type: ImageType, data: Vec<u8>) -> Result<Self, ApiError> {
        if data.len() > MAX_IMAGE_BYTES {
            return Err(ApiError::too_large("bytes", MAX_IMAGE_BYTES));
        }
        if data.is_empty() || !has_signature(media_type, &data) {
            return Err(ApiError::invalid("data"));
        }
        Ok(Self { media_type, data })
    }

    fn len(&self) -> u32 {
        u32::try_from(self.data.len()).unwrap_or(u32::MAX)
    }

    fn parts_from<'image>(
        &'image self,
        upload: &'image ImageUpload,
        offset: u32,
    ) -> ImageParts<'image> {
        let offset = usize::try_from(offset)
            .unwrap_or(usize::MAX)
            .min(self.data.len());
        ImageParts {
            data: &self.data,
            upload: &upload.upload,
            part_len: upload.part_len(),
            offset,
            hasher: Sha256::new_with_prefix(&self.data[..offset]),
        }
    }
}

impl OutgoingImage {
    /// Refuses what the computer would: an empty or oversized image, or one whose bytes are not
    /// of its type.
    pub fn new(
        account: InstanceId,
        media_type: ImageType,
        data: Vec<u8>,
    ) -> Result<Self, ApiError> {
        let image = ImageBytes::new(media_type, data)?;
        Ok(Self { account, image })
    }

    pub fn begin(&self) -> BeginImage {
        BeginImage {
            account: self.account,
            media_type: self.image.media_type,
            bytes: self.image.len(),
        }
    }

    pub fn parts<'image>(&'image self, upload: &'image ImageUpload) -> ImageParts<'image> {
        self.parts_from(upload, 0)
    }

    /// The parts from `offset` on, as after [`ApiError::UploadOffset`].
    pub fn parts_from<'image>(
        &'image self,
        upload: &'image ImageUpload,
        offset: u32,
    ) -> ImageParts<'image> {
        self.image.parts_from(upload, offset)
    }

    pub fn finish(upload: &ImageUpload) -> FinishImage {
        FinishImage {
            upload: upload.upload.clone(),
        }
    }
}

impl OutgoingCrewImage {
    /// Refuses what the computer would, as [`OutgoingImage::new`].
    pub fn new(
        owner: CrewImageFor,
        media_type: ImageType,
        data: Vec<u8>,
    ) -> Result<Self, ApiError> {
        let image = ImageBytes::new(media_type, data)?;
        Ok(Self { owner, image })
    }

    pub fn begin(&self) -> BeginCrewImage {
        BeginCrewImage {
            owner: self.owner.clone(),
            media_type: self.image.media_type,
            bytes: self.image.len(),
        }
    }

    pub fn parts<'image>(&'image self, upload: &'image ImageUpload) -> ImageParts<'image> {
        self.parts_from(upload, 0)
    }

    /// The parts from `offset` on, as after [`ApiError::UploadOffset`].
    pub fn parts_from<'image>(
        &'image self,
        upload: &'image ImageUpload,
        offset: u32,
    ) -> ImageParts<'image> {
        self.image.parts_from(upload, offset)
    }

    /// Not for a member's picture: `crew.setMemberImage` takes its upload.
    pub fn finish(upload: &ImageUpload) -> FinishCrewImage {
        FinishCrewImage {
            upload: upload.upload.clone(),
        }
    }
}

/// An upload's parts in order, each with its running hash.
pub struct ImageParts<'image> {
    data: &'image [u8],
    upload: &'image str,
    part_len: usize,
    offset: usize,
    hasher: Sha256,
}

impl Iterator for ImageParts<'_> {
    type Item = ImagePart;

    fn next(&mut self) -> Option<ImagePart> {
        let rest = self
            .data
            .get(self.offset..)
            .filter(|rest| !rest.is_empty())?;
        let piece = &rest[..rest.len().min(self.part_len)];
        self.hasher.update(piece);
        let part = ImagePart {
            upload: self.upload.to_owned(),
            offset: u32::try_from(self.offset).unwrap_or(u32::MAX),
            data: STANDARD.encode(piece),
            sha256: hex(&self.hasher.clone().finalize()),
        };
        self.offset += piece.len();
        Some(part)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hashes_as_sha256_does() {
        assert_eq!(
            running_hash(b"abc"),
            "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad"
        );
    }

    #[test]
    fn knows_each_type_by_its_first_bytes() {
        assert!(has_signature(ImageType::Png, b"\x89PNG\r\n\x1a\n...."));
        assert!(has_signature(ImageType::Jpeg, b"\xff\xd8\xff\xe0"));
        assert!(has_signature(ImageType::Gif, b"GIF89a.."));
        assert!(has_signature(ImageType::Webp, b"RIFF\0\0\0\0WEBPVP8 "));
        assert!(!has_signature(ImageType::Webp, b"RIFF\0\0\0\0WAVE"));
        assert!(!has_signature(ImageType::Png, b"\xff\xd8\xff\xe0"));
        assert!(!has_signature(ImageType::Unknown, b"\x89PNG\r\n\x1a\n"));
    }

    #[test]
    fn a_computer_that_asks_for_no_part_size_gets_the_usual_one() {
        let upload = |part_bytes| ImageUpload {
            upload: "u1".to_owned(),
            part_bytes,
        };
        assert_eq!(upload(0).part_len(), IMAGE_PART_BYTES);
        assert_eq!(upload(u32::MAX).part_len(), IMAGE_PART_BYTES);
        assert_eq!(upload(1000).part_len(), 1000);
    }
}
