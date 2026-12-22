//! What Linux copied, text or an image, put on this computer's clipboard one after another in
//! the order Linux copied it, and only while the person lets Linux copy.

use std::io::Cursor;

use cm_proto::method::PrefsGet;
use image::{ImageFormat, ImageReader, Limits};
use tauri::AppHandle;
use tauri::image::Image;
use tauri_plugin_clipboard_manager::ClipboardExt as _;
use tokio::sync::mpsc;

use cm_platform::clipboard_image::ImageLimits;

use crate::desktop::host_clipboard::{Change, change};
use crate::link::DaemonLink;

/// Copies waiting for the clipboard; the gate lets through only a few a second anyway.
const QUEUE: usize = 8;
/// The largest copied image this computer takes: as large as a paste into a desktop window.
const LIMITS: ImageLimits = ImageLimits::DESKTOP;

pub(super) enum Copied {
    Text(String),
    /// PNG bytes, unchecked.
    Png(Vec<u8>),
}

pub(super) struct Copies(mpsc::Sender<Copied>);

impl Copies {
    /// Tells `written` what the clipboard is at with each copy that is on it. Ends once the
    /// session drops it.
    pub(super) fn start(
        app: AppHandle,
        link: DaemonLink,
        written: mpsc::UnboundedSender<Option<Change>>,
    ) -> Self {
        let (sender, mut copies) = mpsc::channel::<Copied>(QUEUE);
        tauri::async_runtime::spawn(async move {
            while let Some(copied) = copies.recv().await {
                match link.call_typed::<PrefsGet>(()).await {
                    Ok(preferences) if preferences.copy_from_linux => {
                        if put(&app, copied).await {
                            let _ = written.send(change());
                        }
                    }
                    Ok(_) => tracing::debug!("copying from Linux is off"),
                    Err(error) => {
                        tracing::debug!(code = %error.code, "could not tell whether to copy from Linux");
                    }
                }
            }
        });
        Self(sender)
    }

    pub(super) fn copy(&self, copied: Copied) {
        if self.0.try_send(copied).is_err() {
            tracing::debug!("dropped a copy from Linux behind others");
        }
    }
}

/// Whether the copy is on the clipboard now.
async fn put(app: &AppHandle, copied: Copied) -> bool {
    let written = match copied {
        Copied::Text(text) => app.clipboard().write_text(text),
        Copied::Png(png) => {
            let Ok(Ok((rgba, width, height))) =
                tokio::task::spawn_blocking(move || decode(&png)).await
            else {
                tracing::info!("ignored an image Linux copied that is not a usable PNG");
                return false;
            };
            app.clipboard()
                .write_image(&Image::new_owned(rgba, width, height))
        }
    };
    if let Err(error) = &written {
        tracing::warn!(%error, "could not copy what Claude Desktop copied");
    }
    written.is_ok()
}

/// RGBA pixels of a PNG within the size limits, checked before they are allocated.
fn decode(png: &[u8]) -> Result<(Vec<u8>, u32, u32), image::ImageError> {
    let mut reader = ImageReader::with_format(Cursor::new(png), ImageFormat::Png);
    let mut limits = Limits::default();
    limits.max_image_width = Some(LIMITS.max_dimension);
    limits.max_image_height = Some(LIMITS.max_dimension);
    // The pixels at 16 bits a channel.
    limits.max_alloc = Some(LIMITS.max_pixels * 8);
    reader.limits(limits);
    let decoded = reader.decode()?;
    let (width, height) = (decoded.width(), decoded.height());
    if u64::from(width) * u64::from(height) > LIMITS.max_pixels {
        return Err(image::ImageError::Limits(
            image::error::LimitError::from_kind(image::error::LimitErrorKind::DimensionError),
        ));
    }
    Ok((decoded.into_rgba8().into_raw(), width, height))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn png(width: u32, height: u32) -> Vec<u8> {
        let mut bytes = Vec::new();
        image::RgbaImage::from_pixel(width, height, image::Rgba([1, 2, 3, 255]))
            .write_to(&mut Cursor::new(&mut bytes), ImageFormat::Png)
            .unwrap();
        bytes
    }

    #[test]
    fn decodes_a_copied_png_within_the_limits() {
        let (rgba, width, height) = decode(&png(3, 2)).unwrap();
        assert_eq!((width, height), (3, 2));
        assert_eq!(&rgba[..4], &[1, 2, 3, 255]);
        assert!(decode(b"not a png").is_err());
        assert!(
            decode(&png(LIMITS.max_dimension + 1, 1)).is_err(),
            "wider than allowed"
        );
        assert!(decode(&png(6016, 3384)).is_ok(), "a 6K screenshot");
    }
}
