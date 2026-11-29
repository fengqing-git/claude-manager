//! Bounded, read-only image capture for an explicitly requested paste: into a terminal, with
//! [`ImageLimits::TERMINAL`], or into a desktop app window, with [`ImageLimits::DESKTOP`], which
//! lets a whole high-resolution screenshot through.

#[cfg(any(windows, test))]
mod dib;
#[cfg_attr(windows, path = "windows.rs")]
mod native;
mod png;

use std::fmt;
use std::sync::Arc;
use std::sync::LazyLock;
use std::time::Duration;

use thiserror::Error;
use tokio::sync::{OwnedSemaphorePermit, Semaphore};

const READ_LIMIT: Duration = Duration::from_secs(3);
static READERS: LazyLock<Arc<Semaphore>> = LazyLock::new(|| Arc::new(Semaphore::new(1)));

pub const MAX_PNG_BYTES: usize = 8 * 1024 * 1024;
pub const MAX_TIFF_BYTES: usize = 72 * 1024 * 1024;
pub const MAX_DIMENSION: u32 = 8192;
pub const MAX_PIXELS: u64 = 16 * 1024 * 1024;

/// How large an image a paste takes: as it arrives, as pixels, and as the PNG it becomes.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ImageLimits {
    /// A PNG on the clipboard, and the PNG any image becomes.
    pub max_png_bytes: usize,
    /// A TIFF on the clipboard (macOS screenshots), uncompressed pixels and all.
    pub max_tiff_bytes: usize,
    pub max_dimension: u32,
    pub max_pixels: u64,
}

impl ImageLimits {
    /// A terminal's image paste: 8 MiB, 16 megapixels.
    pub const TERMINAL: Self = Self {
        max_png_bytes: MAX_PNG_BYTES,
        max_tiff_bytes: MAX_TIFF_BYTES,
        max_dimension: MAX_DIMENSION,
        max_pixels: MAX_PIXELS,
    };

    /// A paste into a desktop app window, as the system's own apps take it: a screenshot of a
    /// 6K display (6016 × 3384) and more, up to the 32 MiB a clipboard offer carries.
    pub const DESKTOP: Self = Self {
        max_png_bytes: 32 * 1024 * 1024,
        max_tiff_bytes: 40_000_000 * 4 + 8 * 1024 * 1024,
        max_dimension: 16_384,
        max_pixels: 40_000_000,
    };

    /// What a decoder may allocate: the pixels at 16 bits a channel.
    fn max_alloc(self) -> u64 {
        self.max_pixels * 8
    }
}

pub struct ClipboardImage {
    png: Vec<u8>,
}

impl ClipboardImage {
    pub fn into_png(self) -> Vec<u8> {
        self.png
    }
}

impl fmt::Debug for ClipboardImage {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("ClipboardImage")
            .field("bytes", &self.png.len())
            .finish_non_exhaustive()
    }
}

#[derive(Debug, Error, PartialEq, Eq)]
pub enum ClipboardImageError {
    #[error("paste a valid image up to 8 MiB and 16 megapixels")]
    Invalid,
    #[error("the clipboard changed while its image was being read")]
    Changed,
    #[error("another clipboard image is still being read")]
    Busy,
    #[error("the clipboard image took too long to read")]
    Timeout,
    #[error("the clipboard image reader did not finish")]
    Worker,
}

/// Performs blocking clipboard work. Call on a worker thread, never a UI thread.
pub fn read_png() -> Result<Option<ClipboardImage>, ClipboardImageError> {
    read_png_with(ImageLimits::TERMINAL)
}

/// [`read_png`] within other limits.
pub fn read_png_with(limits: ImageLimits) -> Result<Option<ClipboardImage>, ClipboardImageError> {
    native::read(limits)
}

/// A timed-out native read keeps its single worker slot until it returns.
pub async fn capture_png() -> Result<Option<ClipboardImage>, ClipboardImageError> {
    capture_png_with(ImageLimits::TERMINAL).await
}

/// [`capture_png`] within other limits.
pub async fn capture_png_with(
    limits: ImageLimits,
) -> Result<Option<ClipboardImage>, ClipboardImageError> {
    let permit = Arc::clone(&READERS)
        .try_acquire_owned()
        .map_err(|_| ClipboardImageError::Busy)?;
    capture_with(permit, move || read_png_with(limits)).await
}

async fn capture_with(
    permit: OwnedSemaphorePermit,
    read: impl FnOnce() -> Result<Option<ClipboardImage>, ClipboardImageError> + Send + 'static,
) -> Result<Option<ClipboardImage>, ClipboardImageError> {
    let task = tokio::task::spawn_blocking(move || {
        let _permit = permit;
        read()
    });
    tokio::time::timeout(READ_LIMIT, task)
        .await
        .map_err(|_| ClipboardImageError::Timeout)?
        .map_err(|_| ClipboardImageError::Worker)?
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test(start_paused = true)]
    async fn timed_out_native_read_retains_its_slot_until_it_returns() {
        let slots = Arc::new(Semaphore::new(1));
        let permit = Arc::clone(&slots).try_acquire_owned().unwrap();
        let (started, ready) = tokio::sync::oneshot::channel();
        let (release, blocked) = std::sync::mpsc::channel();
        let task = tokio::spawn(capture_with(permit, move || {
            started.send(()).unwrap();
            blocked.recv().unwrap();
            Ok(None)
        }));
        ready.await.unwrap();
        tokio::time::advance(READ_LIMIT).await;
        assert_eq!(
            task.await.unwrap().unwrap_err(),
            ClipboardImageError::Timeout
        );
        assert_eq!(slots.available_permits(), 0);
        release.send(()).unwrap();
        let returned = slots.acquire().await.unwrap();
        drop(returned);
        assert_eq!(slots.available_permits(), 1);
    }

    #[test]
    fn debug_does_not_expose_image_bytes() {
        let image = ClipboardImage {
            png: b"private screenshot data".to_vec(),
        };
        assert!(!format!("{image:?}").contains("private screenshot"));
    }
}
