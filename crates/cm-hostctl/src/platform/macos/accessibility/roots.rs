//! Where requests start: applications and their windows.

use std::collections::HashSet;

use objc2_core_foundation::{CFBoolean, CFType, CGPoint};

use super::super::super::{PlatformError, Point, Rect, UiTarget};
use super::super::windows::{self, ListedWindow};
use super::super::{apps, cf_values};
use super::element::{self, AxFailure, Element};

/// Windows asked of one app; more than any real app has open.
const MAX_WINDOWS: usize = 500;
/// Listing windows asks every app with off-screen windows, so a hung one gets less patience.
const QUICK_TIMEOUT_SECONDS: f32 = 0.25;
/// Frames read through Accessibility and the window server differ by rounding at most.
const FRAME_TOLERANCE: f64 = 1.0;

pub(super) fn root(target: &UiTarget) -> Result<Element, PlatformError> {
    match target {
        UiTarget::Focused => focused_application(),
        UiTarget::App(pid) => {
            let pid = i32::try_from(*pid)
                .ok()
                .filter(|&pid| apps::is_running(pid))
                .ok_or_else(|| {
                    PlatformError::NotFound(format!("application with process id {pid}"))
                })?;
            Ok(Element::application(pid))
        }
        UiTarget::Window(id) => window(*id),
    }
}

fn focused_application() -> Result<Element, PlatformError> {
    let focused = Element::system_wide()
        .attribute("AXFocusedApplication")
        .ok()
        .flatten()
        .as_deref()
        .and_then(Element::from_value);
    if let Some(application) = focused {
        application.set_timeout(element::MESSAGING_TIMEOUT_SECONDS);
        return Ok(application);
    }
    apps::frontmost_pid()
        .map(Element::application)
        .ok_or_else(|| PlatformError::NotFound("an application with the keyboard focus".to_owned()))
}

fn window(id: u64) -> Result<Element, PlatformError> {
    let not_found = || PlatformError::NotFound(format!("window {id}"));
    let listed = windows::find(id).ok_or_else(not_found)?;
    let application = Element::application(listed.pid);
    let candidates = application
        .elements("AXWindows", MAX_WINDOWS)
        .map_err(|failure| failure_for_window(failure, id))?;
    candidates
        .iter()
        .find(|candidate| candidate.window_id() == Some(listed.id))
        .or_else(|| {
            candidates
                .iter()
                .find(|candidate| has_frame(candidate, &listed))
        })
        .cloned()
        .ok_or_else(|| {
            PlatformError::NotFound(format!("window {id} in the app's Accessibility tree"))
        })
}

fn failure_for_window(failure: AxFailure, id: u64) -> PlatformError {
    match failure {
        AxFailure::NotResponding => {
            PlatformError::Failed("the window's app is not responding".to_owned())
        }
        AxFailure::Disabled => {
            PlatformError::PermissionDenied(super::super::super::Permission::Accessibility)
        }
        _ => PlatformError::NotFound(format!("window {id}")),
    }
}

/// Matches by frame when the window server id is not available.
fn has_frame(candidate: &Element, listed: &ListedWindow) -> bool {
    frame(candidate).is_some_and(|frame| same_frame(frame, listed.bounds))
}

fn frame(element: &Element) -> Option<Rect> {
    let origin = element.attribute("AXPosition").ok()??;
    let size = element.attribute("AXSize").ok()??;
    let origin = element::point(&origin)?;
    let size = element::size(&size)?;
    Some(Rect {
        x: origin.x,
        y: origin.y,
        width: size.width,
        height: size.height,
    })
}

fn same_frame(a: Rect, b: Rect) -> bool {
    (a.x - b.x).abs() <= FRAME_TOLERANCE
        && (a.y - b.y).abs() <= FRAME_TOLERANCE
        && (a.width - b.width).abs() <= FRAME_TOLERANCE
        && (a.height - b.height).abs() <= FRAME_TOLERANCE
}

/// Window server ids of `pid`'s minimized windows among `off_screen`.
pub(in super::super) fn minimized_windows(pid: i32, off_screen: &[&ListedWindow]) -> HashSet<u32> {
    let application = Element::application(pid);
    application.set_timeout(QUICK_TIMEOUT_SECONDS);
    let Ok(candidates) = application.elements("AXWindows", MAX_WINDOWS) else {
        return HashSet::new();
    };
    candidates
        .iter()
        .filter(|candidate| {
            candidate.set_timeout(QUICK_TIMEOUT_SECONDS);
            candidate
                .attribute("AXMinimized")
                .ok()
                .flatten()
                .as_deref()
                .and_then(cf_values::boolean)
                .unwrap_or(false)
        })
        .filter_map(|candidate| {
            candidate.window_id().or_else(|| {
                off_screen
                    .iter()
                    .find(|listed| has_frame(candidate, listed))
                    .map(|listed| listed.id)
            })
        })
        .collect()
}

/// The process a click at `point` reaches; `None` where Accessibility can't tell.
pub(in super::super) fn owner_at(point: Point) -> Option<u32> {
    let point = CGPoint {
        x: point.x,
        y: point.y,
    };
    let element = Element::at(point).ok().flatten()?;
    u32::try_from(element.pid()?).ok()
}

/// Makes the app frontmost through Accessibility, which works from a background process
/// where activation requests may be ignored.
pub(in super::super) fn bring_to_front(pid: i32) -> bool {
    let truth: &CFType = CFBoolean::new(true).as_ref();
    Element::application(pid).set("AXFrontmost", truth).is_ok()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn treats_frames_within_rounding_as_the_same() {
        let a = Rect {
            x: 10.0,
            y: 20.0,
            width: 300.0,
            height: 200.0,
        };
        assert!(same_frame(a, Rect { x: 10.5, ..a }));
        assert!(!same_frame(a, Rect { width: 310.0, ..a }));
    }
}
