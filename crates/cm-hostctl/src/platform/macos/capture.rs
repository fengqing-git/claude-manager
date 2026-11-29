//! Screenshots through ScreenCaptureKit's `SCScreenshotManager` (macOS 14 and later), in
//! process.
//!
//! ScreenCaptureKit answers on its own queues. Everything that crosses back to the waiting
//! desktop thread is plain data (pixels or an error), so no Objective-C object changes
//! threads.

#![allow(unsafe_code)]

use std::sync::mpsc::{self, Sender};
use std::time::Duration;

use block2::RcBlock;
use objc2::AllocAnyThread;
use objc2::rc::Retained;
use objc2_core_foundation::{CGPoint, CGRect, CGSize};
use objc2_core_graphics::{CGImage, kCGColorSpaceSRGB};
use objc2_foundation::{NSArray, NSError};
use objc2_screen_capture_kit::{
    SCCaptureResolutionType, SCContentFilter, SCScreenshotManager, SCShareableContent,
    SCStreamConfiguration, SCStreamErrorCode,
};

use super::super::{CaptureTarget, Frame, Permission, PlatformError, Rect};
use super::{displays, main_loop, pixels, system, windows};

const CAPTURE_TIMEOUT: Duration = Duration::from_secs(10);
/// `kCVPixelFormatType_32BGRA`.
const PIXEL_FORMAT_BGRA: u32 = u32::from_be_bytes(*b"BGRA");

type Pixels = Result<(u32, u32, Vec<u8>), PlatformError>;

#[derive(Debug, Clone, Copy, PartialEq)]
enum Source {
    /// A display, or part of it in the display's own points.
    Display {
        id: u32,
        area: Option<CGRect>,
    },
    Window {
        id: u32,
    },
}

#[derive(Debug, Clone, Copy, PartialEq)]
struct Plan {
    source: Source,
    /// What the pixels will cover in the global space.
    bounds: Rect,
    /// Pixels per point of the display, when known before asking ScreenCaptureKit.
    scale: f64,
}

pub(super) fn capture(target: &CaptureTarget) -> Result<Frame, PlatformError> {
    system::require_screen_recording()?;
    let plan = plan(target)?;
    let (sender, replies) = mpsc::channel::<Pixels>();
    let handler = RcBlock::new(
        move |content: *mut SCShareableContent, error: *mut NSError| {
            // SAFETY: ScreenCaptureKit passes either live content or a live error, valid for the
            // duration of this call.
            let (content, error) = unsafe { (content.as_ref(), error.as_ref()) };
            let started = match content {
                Some(content) => start(content, plan, sender.clone()),
                None => Err(capture_error(error)),
            };
            if let Err(error) = started {
                let _ = sender.send(Err(error));
            }
        },
    );
    // SAFETY: the handler has the signature the method declares and keeps no borrowed data.
    unsafe {
        SCShareableContent::getShareableContentExcludingDesktopWindows_onScreenWindowsOnly_completionHandler(
            true, false, &handler,
        );
    }
    let (width, height, rgba) = main_loop::wait_for(&replies, CAPTURE_TIMEOUT)
        .unwrap_or_else(|| Err(PlatformError::Failed("the screenshot timed out".to_owned())))?;
    Ok(Frame {
        width,
        height,
        rgba,
        bounds: plan.bounds,
    })
}

fn plan(target: &CaptureTarget) -> Result<Plan, PlatformError> {
    match target {
        CaptureTarget::Display(id) => {
            let display = displays::list()?
                .into_iter()
                .find(|display| display.id == *id)
                .ok_or_else(|| PlatformError::NotFound(format!("display {id}")))?;
            Ok(Plan {
                source: Source::Display {
                    id: *id,
                    area: None,
                },
                bounds: display.bounds,
                scale: display.scale,
            })
        }
        CaptureTarget::Region(region) => {
            let is_valid = [region.x, region.y, region.width, region.height]
                .iter()
                .all(|value| value.is_finite())
                && region.width > 0.0
                && region.height > 0.0;
            if !is_valid {
                return Err(PlatformError::Failed(
                    "the area to capture is empty".to_owned(),
                ));
            }
            let list = displays::list()?;
            let (display, part) = displays::covering(&list, *region)
                .ok_or_else(|| PlatformError::NotFound("a display showing that area".to_owned()))?;
            let local = snap_to_pixels(
                Rect {
                    x: part.x - display.bounds.x,
                    y: part.y - display.bounds.y,
                    ..part
                },
                display.scale,
            );
            Ok(Plan {
                source: Source::Display {
                    id: display.id,
                    area: Some(CGRect::new(
                        CGPoint::new(local.x, local.y),
                        CGSize::new(local.width, local.height),
                    )),
                },
                bounds: Rect {
                    x: local.x + display.bounds.x,
                    y: local.y + display.bounds.y,
                    ..local
                },
                scale: display.scale,
            })
        }
        CaptureTarget::Window(id) => {
            let window = windows::find(*id)
                .ok_or_else(|| PlatformError::NotFound(format!("window {id}")))?;
            let scale = displays::list()?
                .iter()
                .find(|display| display.bounds.contains(window.bounds.center()))
                .map_or(1.0, |display| display.scale);
            Ok(Plan {
                source: Source::Window { id: window.id },
                bounds: window.bounds,
                scale,
            })
        }
    }
}

/// Widens a display-local area to whole pixels, so the pixels cover exactly its bounds.
fn snap_to_pixels(area: Rect, scale: f64) -> Rect {
    let scale = if scale > 0.0 { scale } else { 1.0 };
    let left = (area.x * scale).floor();
    let top = (area.y * scale).floor();
    let right = ((area.x + area.width) * scale).ceil();
    let bottom = ((area.y + area.height) * scale).ceil();
    Rect {
        x: left / scale,
        y: top / scale,
        width: (right - left) / scale,
        height: (bottom - top) / scale,
    }
}

/// Builds the filter and configuration and asks for the image; runs on ScreenCaptureKit's
/// queue.
fn start(
    content: &SCShareableContent,
    plan: Plan,
    sender: Sender<Pixels>,
) -> Result<(), PlatformError> {
    let filter = filter(content, plan.source)?;
    // SAFETY: reading a property of a live filter.
    let reported_scale = f64::from(unsafe { filter.pointPixelScale() });
    let scale = if reported_scale > 0.0 {
        reported_scale
    } else {
        plan.scale
    };
    let configuration = configuration(plan, scale);
    let handler = RcBlock::new(move |image: *mut CGImage, error: *mut NSError| {
        // SAFETY: ScreenCaptureKit passes either a live image or a live error, valid for the
        // duration of this call.
        let (image, error) = unsafe { (image.as_ref(), error.as_ref()) };
        let pixels = match image {
            Some(image) => pixels::to_rgba(image),
            None => Err(capture_error(error)),
        };
        let _ = sender.send(pixels);
    });
    // SAFETY: filter and configuration are live; the handler has the declared signature and
    // keeps no borrowed data.
    unsafe {
        SCScreenshotManager::captureImageWithFilter_configuration_completionHandler(
            &filter,
            &configuration,
            Some(&handler),
        );
    }
    Ok(())
}

fn filter(
    content: &SCShareableContent,
    source: Source,
) -> Result<Retained<SCContentFilter>, PlatformError> {
    match source {
        Source::Display { id, .. } => {
            // SAFETY: reading properties of live ScreenCaptureKit objects.
            let display = unsafe {
                content
                    .displays()
                    .iter()
                    .find(|display| display.displayID() == id)
            }
            .ok_or_else(|| PlatformError::NotFound(format!("display {id}")))?;
            // SAFETY: a freshly allocated filter initialised with a live display.
            Ok(unsafe {
                SCContentFilter::initWithDisplay_excludingWindows(
                    SCContentFilter::alloc(),
                    &display,
                    &NSArray::new(),
                )
            })
        }
        Source::Window { id } => {
            // SAFETY: reading properties of live ScreenCaptureKit objects.
            let window = unsafe {
                content
                    .windows()
                    .iter()
                    .find(|window| window.windowID() == id)
            }
            .ok_or_else(|| PlatformError::NotFound(format!("window {id} on screen")))?;
            // SAFETY: a freshly allocated filter initialised with a live window.
            Ok(unsafe {
                SCContentFilter::initWithDesktopIndependentWindow(SCContentFilter::alloc(), &window)
            })
        }
    }
}

fn configuration(plan: Plan, scale: f64) -> Retained<SCStreamConfiguration> {
    let pixels = |points: f64| ((points * scale).round() as usize).max(1);
    // SAFETY: creating and configuring a configuration object this function owns, with
    // values of the documented types.
    unsafe {
        let configuration = SCStreamConfiguration::new();
        configuration.setWidth(pixels(plan.bounds.width));
        configuration.setHeight(pixels(plan.bounds.height));
        configuration.setPixelFormat(PIXEL_FORMAT_BGRA);
        configuration.setColorSpaceName(kCGColorSpaceSRGB);
        configuration.setCaptureResolution(SCCaptureResolutionType::Best);
        // The tools draw the pointer themselves when asked, from `cursor()`.
        configuration.setShowsCursor(false);
        match plan.source {
            Source::Display {
                area: Some(area), ..
            } => configuration.setSourceRect(area),
            Source::Display { area: None, .. } => {}
            // Without the shadow the image is exactly the window's frame, which keeps the
            // mapping from pixels to the global space exact.
            Source::Window { .. } => configuration.setIgnoreShadowsSingleWindow(true),
        }
        configuration
    }
}

fn capture_error(error: Option<&NSError>) -> PlatformError {
    let Some(error) = error else {
        return PlatformError::Failed("the screenshot failed".to_owned());
    };
    if error.code() == SCStreamErrorCode::UserDeclined.0 {
        return PlatformError::PermissionDenied(Permission::ScreenRecording);
    }
    PlatformError::Failed(format!(
        "the screenshot failed: {}",
        error.localizedDescription()
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn snaps_areas_outward_to_whole_pixels() {
        let area = Rect {
            x: 10.3,
            y: 0.75,
            width: 100.1,
            height: 50.0,
        };
        let snapped = snap_to_pixels(area, 2.0);
        assert_eq!(
            snapped,
            Rect {
                x: 10.0,
                y: 0.5,
                width: 100.5,
                height: 50.5,
            }
        );
        assert_eq!(snap_to_pixels(area, 1.0).width, 101.0);
    }
}
