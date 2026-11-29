//! What `chat.addImage` is checked for: a whole image, or one part of it with `imageParts`.

use serde_json::Value;

use crate::command::AddChatImage;
use crate::limits;
use crate::request::{RequestError, ViewerRequest};

/// The bytes `data` decodes to, when it is padded base64 of something.
fn decoded_len(data: &str) -> Option<usize> {
    let body = data.trim_end_matches('=');
    let padding = data.len() - body.len();
    let is_base64 = !body.is_empty()
        && padding <= 2
        && body
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'+' || b == b'/');
    is_base64.then_some(body.len() * 3 / 4)
}

/// Where a part sits in its image: offset and total, and the upload it continues.
fn check_part(image: &AddChatImage, decoded: usize) -> Result<(), RequestError> {
    let total = image.total.ok_or(RequestError::Invalid("total"))? as usize;
    if total == 0 {
        return Err(RequestError::Invalid("total"));
    }
    if total > limits::MAX_IMAGE_BYTES {
        return Err(RequestError::TooLong {
            field: "total",
            limit: limits::MAX_IMAGE_BYTES,
        });
    }
    let offset = image.offset.ok_or(RequestError::Invalid("offset"))? as usize;
    match (&image.upload, offset) {
        (None, 0) => {}
        (Some(upload), 1..) if limits::is_valid_key(upload) => {}
        _ => return Err(RequestError::Invalid("upload")),
    }
    if offset + decoded > total {
        return Err(RequestError::Invalid("data"));
    }
    Ok(())
}

impl ViewerRequest for AddChatImage {
    fn check_shape(_: &Value) -> Result<(), serde_json::Error> {
        Ok(())
    }
    fn validate(&self) -> Result<(), RequestError> {
        let most = if self.is_part() {
            limits::MAX_IMAGE_PART_BYTES
        } else {
            limits::MAX_IMAGE_BYTES
        };
        let limit = limits::base64_len(most);
        if self.data.len() > limit {
            return Err(RequestError::TooLong {
                field: "data",
                limit,
            });
        }
        let decoded = decoded_len(&self.data).ok_or(RequestError::Invalid("data"))?;
        if self.is_part() {
            check_part(self, decoded)?;
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn counts_the_bytes_base64_decodes_to() {
        assert_eq!(decoded_len("iVBORw0KGgo="), Some(8));
        assert_eq!(decoded_len("YWJj"), Some(3));
        assert_eq!(decoded_len("YQ=="), Some(1));
        for bad in ["", "====", "abc===", "a b="] {
            assert_eq!(decoded_len(bad), None, "{bad}");
        }
    }
}
