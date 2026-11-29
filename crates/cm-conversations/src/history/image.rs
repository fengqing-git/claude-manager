//! A message's images, kept in its record as base64: which the app shows, and the original in
//! pieces for `chat.image`. Only data in the record itself is read, never a path it names. The
//! kind is the one the bytes show, and must be one a browser draws without running anything.

use cm_chat_proto::limits::{IMAGE_CHUNK_BYTES, MAX_IMAGE_BYTES, MAX_THUMBNAIL_BYTES};
use cm_chat_proto::{ChatImage, ChatImageChunk, ImageType};
use serde_json::Value;

use super::error::HistoryError;

/// Images of one message that can be asked for, as history.py's `read_image`.
pub(crate) const MAX_IMAGE_INDEX: usize = 100;
/// A piece of the original: whole base64 groups, so a piece is the data's own text.
const CHUNK_BYTES: usize = IMAGE_CHUNK_BYTES / 3 * 3;
const DECLARED: [&str; 4] = ["image/png", "image/jpeg", "image/gif", "image/webp"];

/// An image the app may pass on.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Usable<'a> {
    pub(crate) media_type: ImageType,
    pub(crate) data: &'a str,
    pub(crate) bytes: usize,
}

/// The image block's data, when it is base64 of an image the app shows, within the limits.
pub(crate) fn usable(block: &Value) -> Result<Usable<'_>, HistoryError> {
    let source = block
        .get("source")
        .and_then(Value::as_object)
        .ok_or(HistoryError::UnusableImage)?;
    let declared = source.get("media_type").and_then(Value::as_str);
    let is_declared = declared.is_some_and(|kind| DECLARED.contains(&kind));
    let data = source.get("data").and_then(Value::as_str);
    let (true, true, Some(data)) = (
        source.get("type").and_then(Value::as_str) == Some("base64"),
        is_declared,
        data,
    ) else {
        return Err(HistoryError::UnusableImage);
    };
    let bytes = decoded_len(data).ok_or(HistoryError::UnusableImage)?;
    if bytes > MAX_IMAGE_BYTES {
        return Err(HistoryError::UnusableImage);
    }
    let media_type = sniff(&decode_head(data)).ok_or(HistoryError::UnusableImage)?;
    Ok(Usable {
        media_type,
        data,
        bytes,
    })
}

/// How the message lists the image: what it is, or `unknown` with no size for one the app
/// will not show, so the count stays the message's.
pub(crate) fn chat_image(block: &Value, id: String) -> ChatImage {
    match usable(block) {
        Ok(image) => ChatImage {
            id,
            media_type: image.media_type,
            bytes: u32::try_from(image.bytes).unwrap_or(u32::MAX),
            // A small original is its own preview.
            thumbnail: (image.data.len() <= MAX_THUMBNAIL_BYTES).then(|| image.data.to_owned()),
        },
        Err(_) => ChatImage {
            id,
            media_type: ImageType::Unknown,
            bytes: 0,
            thumbnail: None,
        },
    }
}

/// The piece of the original from byte `offset`, a piece's `next` or 0.
pub(crate) fn chunk(image: &Usable<'_>, offset: u32) -> Result<ChatImageChunk, HistoryError> {
    let offset = usize::try_from(offset).map_err(|_| HistoryError::BadOffset)?;
    if !offset.is_multiple_of(CHUNK_BYTES) || (offset > 0 && offset >= image.bytes) {
        return Err(HistoryError::BadOffset);
    }
    let start = offset / 3 * 4;
    let end = (start + CHUNK_BYTES / 3 * 4).min(image.data.len());
    let mut data = image.data.get(start..end).unwrap_or_default().to_owned();
    // Unpadded data gets its padding, so every piece is base64 of its own.
    data.extend(std::iter::repeat_n('=', (4 - data.len() % 4) % 4));
    let next = offset + CHUNK_BYTES;
    Ok(ChatImageChunk {
        media_type: image.media_type,
        data,
        next: (next < image.bytes)
            .then(|| u32::try_from(next).ok())
            .flatten(),
    })
}

fn is_base64(byte: u8) -> bool {
    byte.is_ascii_alphanumeric() || byte == b'+' || byte == b'/'
}

/// The size of what `data` holds when it is base64: `[A-Za-z0-9+/]+={0,2}`, of a length that
/// decodes.
fn decoded_len(data: &str) -> Option<usize> {
    let body = data.trim_end_matches('=');
    let padding = data.len() - body.len();
    if body.is_empty() || padding > 2 || !body.bytes().all(is_base64) {
        return None;
    }
    let rest = body.len() % 4;
    if rest == 1 || (padding > 0 && !data.len().is_multiple_of(4)) {
        return None;
    }
    Some(body.len() / 4 * 3 + rest.saturating_sub(1))
}

fn value_of(byte: u8) -> u32 {
    match byte {
        b'A'..=b'Z' => u32::from(byte - b'A'),
        b'a'..=b'z' => u32::from(byte - b'a') + 26,
        b'0'..=b'9' => u32::from(byte - b'0') + 52,
        b'+' => 62,
        _ => 63,
    }
}

/// The first bytes `data` decodes to, enough to tell the kind.
fn decode_head(data: &str) -> Vec<u8> {
    let body = data.trim_end_matches('=').as_bytes();
    let mut bytes = Vec::with_capacity(12);
    for group in body.chunks(4).take(4) {
        let bits = group
            .iter()
            .fold(0_u32, |bits, byte| (bits << 6) | value_of(*byte))
            << (6 * (4 - group.len()));
        let whole = bits.to_be_bytes();
        bytes.extend_from_slice(&whole[1..group.len().max(1)]);
    }
    bytes
}

fn sniff(head: &[u8]) -> Option<ImageType> {
    if head.starts_with(b"\x89PNG\r\n\x1a\n") {
        Some(ImageType::Png)
    } else if head.starts_with(&[0xff, 0xd8, 0xff]) {
        Some(ImageType::Jpeg)
    } else if head.starts_with(b"GIF87a") || head.starts_with(b"GIF89a") {
        Some(ImageType::Gif)
    } else if head.len() >= 12 && head.starts_with(b"RIFF") && &head[8..12] == b"WEBP" {
        Some(ImageType::Webp)
    } else {
        None
    }
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    const PNG: &str = "iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAYAAAAfFcSJAAAADUlEQVR4nGNgYGD4DwABBAEAWLS3QwAAAABJRU5ErkJggg==";

    fn block(media: &str, data: &str) -> Value {
        json!({"type": "image", "source": {"type": "base64", "media_type": media, "data": data}})
    }

    #[test]
    fn tells_the_kind_by_the_bytes() {
        assert_eq!(sniff(&decode_head(PNG)), Some(ImageType::Png));
        assert_eq!(sniff(&decode_head("/9j/4AAQ")), Some(ImageType::Jpeg));
        assert_eq!(sniff(&decode_head("R0lGODlhAQAB")), Some(ImageType::Gif));
        assert_eq!(
            sniff(&decode_head("UklGRiQAAABXRUJQVlA4")),
            Some(ImageType::Webp)
        );
        assert_eq!(sniff(&decode_head("QUJD")), None);
        // Labelled as one kind and another inside: the bytes say what it is.
        let labelled = block("image/jpeg", PNG);
        let image = usable(&labelled).unwrap();
        assert_eq!(image.media_type, ImageType::Png);
        assert_eq!(image.bytes, 70);
    }

    #[test]
    fn counts_what_base64_holds() {
        assert_eq!(decoded_len("QUJD"), Some(3));
        assert_eq!(decoded_len("QUI="), Some(2));
        assert_eq!(decoded_len("QQ=="), Some(1));
        assert_eq!(decoded_len("QUI"), Some(2));
        assert_eq!(decoded_len("Q"), None);
        assert_eq!(decoded_len("QUJD="), None);
        assert_eq!(decoded_len("QU=D"), None);
        assert_eq!(decoded_len(""), None);
    }

    #[test]
    fn pieces_join_up_to_the_original() {
        let data = format!("iVBORw0KGgo{}", "A".repeat(CHUNK_BYTES / 3 * 4 * 2 + 1));
        let image = Usable {
            media_type: ImageType::Png,
            data: &data,
            bytes: decoded_len(&data).unwrap(),
        };
        let mut joined = String::new();
        let mut offset = 0;
        loop {
            let piece = chunk(&image, offset).unwrap();
            assert!(
                piece.data.len().is_multiple_of(4) && piece.data.len() <= CHUNK_BYTES / 3 * 4 + 4
            );
            joined.push_str(&piece.data);
            match piece.next {
                Some(next) => offset = next,
                None => break,
            }
        }
        assert!(joined.starts_with(&data));
        assert!(chunk(&image, 1).is_err());
        assert!(chunk(&image, u32::try_from(CHUNK_BYTES * 9).unwrap()).is_err());
    }
}
