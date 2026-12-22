//! What this computer's clipboard holds when the person pastes into a desktop window: files
//! copied in Finder or Explorer, otherwise text and an image (PNG, TIFF or DIB, as PNG). Read
//! only for that paste.

#[cfg(target_os = "macos")]
mod macos;
#[cfg(windows)]
mod windows;

use std::path::PathBuf;

use cm_desktop_wire::{
    ClipboardItem, MAX_CLIPBOARD_BYTES, MAX_CLIPBOARD_OFFER_BYTES, MAX_TRANSFER_FILES,
};
use cm_platform::clipboard_image::{ClipboardImage, ImageLimits, capture_png_with};
use cm_proto::ApiError;
use tauri::AppHandle;
use tauri_plugin_clipboard_manager::ClipboardExt as _;

use crate::error::ShellError;

// A pasted screenshot fits a clipboard offer whole.
const _: () = assert!(ImageLimits::DESKTOP.max_png_bytes <= MAX_CLIPBOARD_OFFER_BYTES);

const TEXT: &str = "text/plain;charset=utf-8";
const PNG: &str = "image/png";

/// A number this computer's clipboard has until something else is copied.
pub(super) type Change = i64;

/// Which one it has now; `None` where the system does not say.
pub(super) fn change() -> Option<Change> {
    #[cfg(target_os = "macos")]
    return Some(macos::change());
    #[cfg(windows)]
    return windows::change();
    #[cfg(not(any(target_os = "macos", windows)))]
    None
}

/// A paste's contents.
#[derive(Debug, Default, PartialEq, Eq)]
pub(super) struct Pasted {
    /// Clipboard data and its bytes, in order.
    pub(super) items: Vec<ClipboardItem>,
    pub(super) payload: Vec<u8>,
    pub(super) files: Vec<PathBuf>,
}

impl Pasted {
    pub(super) fn is_empty(&self) -> bool {
        self.items.is_empty() && self.files.is_empty()
    }
}

/// Reads the clipboard for a paste.
pub(super) async fn read(app: &AppHandle) -> Result<Pasted, ApiError> {
    let files = tokio::task::spawn_blocking(file_paths)
        .await
        .map_err(ShellError::from)?;
    if files.len() > MAX_TRANSFER_FILES {
        return Err(ApiError::invalid_request("too many files to paste at once"));
    }
    // Copied files come with their names as text and their icons as images: the files are
    // what the person copied.
    if !files.is_empty() {
        return Ok(Pasted {
            files,
            ..Pasted::default()
        });
    }
    let clipboard = app.clone();
    let text = tokio::task::spawn_blocking(move || clipboard.clipboard().read_text())
        .await
        .map_err(ShellError::from)?
        .ok()
        .filter(|text| !text.is_empty());
    let png = match capture_png_with(ImageLimits::DESKTOP).await {
        Ok(image) => image.map(ClipboardImage::into_png),
        Err(error) => {
            tracing::info!(%error, "left the clipboard's image out of a paste");
            None
        }
    };
    offer(text, png)
}

/// Text and an image as clipboard items, within the limits.
fn offer(text: Option<String>, png: Option<Vec<u8>>) -> Result<Pasted, ApiError> {
    let mut pasted = Pasted::default();
    if let Some(text) = text {
        if text.len() > MAX_CLIPBOARD_BYTES {
            return Err(ApiError::invalid_request(
                "the clipboard text is too long to paste",
            ));
        }
        pasted.push(TEXT, text.into_bytes());
    }
    if let Some(png) = png {
        if pasted.payload.len() + png.len() > MAX_CLIPBOARD_OFFER_BYTES {
            return Err(ApiError::invalid_request(
                "the clipboard image is too large to paste",
            ));
        }
        pasted.push(PNG, png);
    }
    Ok(pasted)
}

impl Pasted {
    fn push(&mut self, mime: &str, bytes: Vec<u8>) {
        let len = u32::try_from(bytes.len()).expect("clipboard items are capped far below 4 GiB");
        self.items.push(ClipboardItem {
            mime: mime.to_owned(),
            len,
        });
        self.payload.extend_from_slice(&bytes);
    }
}

/// The files on the clipboard, one more than may be pasted at most.
fn file_paths() -> Vec<PathBuf> {
    #[cfg(target_os = "macos")]
    return macos::file_paths(MAX_TRANSFER_FILES + 1);
    #[cfg(windows)]
    return windows::file_paths(MAX_TRANSFER_FILES + 1);
    #[cfg(not(any(target_os = "macos", windows)))]
    Vec::new()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn offers_text_then_the_image() {
        let pasted = offer(Some("hi".to_owned()), Some(vec![1, 2, 3])).unwrap();
        assert_eq!(
            pasted.items,
            [
                ClipboardItem {
                    mime: TEXT.to_owned(),
                    len: 2
                },
                ClipboardItem {
                    mime: PNG.to_owned(),
                    len: 3
                }
            ]
        );
        assert_eq!(pasted.payload, b"hi\x01\x02\x03");
        assert!(offer(None, None).unwrap().is_empty());
    }

    #[test]
    fn refuses_what_is_over_the_limits() {
        assert!(offer(Some("a".repeat(MAX_CLIPBOARD_BYTES + 1)), None).is_err());
        assert!(offer(None, Some(vec![0; MAX_CLIPBOARD_OFFER_BYTES + 1])).is_err());
        assert!(offer(None, Some(vec![0; 1024])).is_ok());
    }
}
