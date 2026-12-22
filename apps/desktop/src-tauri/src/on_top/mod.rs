//! Small windows of the app's above every other app's, which come up without the app coming to
//! the front and without the keyboard leaving what the person types in: the voice capsule,
//! plugins' floating windows, and the notice window. Which screen they go to, showing them that
//! way on each system, and the look of the app's own pages in them.

pub(crate) mod geometry;
pub(crate) mod look;
#[cfg(target_os = "macos")]
pub(crate) mod mac;
#[cfg(target_os = "macos")]
pub(crate) mod quiet;
#[cfg(windows)]
pub(crate) mod windows;

use tauri::{AppHandle, WebviewWindow};

use self::geometry::{Point, Rect, Screen};
#[cfg(target_os = "macos")]
use self::mac as platform;
#[cfg(windows)]
use self::windows as platform;

/// Elsewhere a window goes to the first screen, and shows as any other.
#[cfg(not(any(target_os = "macos", windows)))]
mod platform {
    use tauri::WebviewWindow;

    use super::Layer;
    use super::geometry::{Point, Rect};

    pub(super) fn pointer() -> Option<Point> {
        None
    }

    pub(super) fn show_at(_: &WebviewWindow, _: Rect, _: Layer) {}

    pub(super) fn hide(_: &WebviewWindow) {}

    pub(super) fn frame(_: &WebviewWindow) -> Option<Rect> {
        None
    }

    pub(super) fn move_to(_: &WebviewWindow, _: Rect) {}
}

/// How far above the others a window shows.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Layer {
    /// Something to look at, which no shortcut reaches.
    Display,
    /// A window to use, which the person can also reach with the keyboard.
    Window,
}

/// Where the pointer is. Any thread.
pub(crate) fn pointer() -> Option<Point> {
    platform::pointer()
}

/// On the main thread: shows the window at `frame` without activating the app.
pub(crate) fn show_at(window: &WebviewWindow, frame: Rect, layer: Layer) {
    platform::show_at(window, frame, layer);
}

/// On the main thread: takes the window off the screen, until it is shown again.
pub(crate) fn hide(window: &WebviewWindow) {
    platform::hide(window);
}

/// On the main thread: where the window is.
pub(crate) fn frame(window: &WebviewWindow) -> Option<Rect> {
    platform::frame(window)
}

/// On the main thread: moves a window that shows to `frame`, without activating the app.
pub(crate) fn move_to(window: &WebviewWindow, frame: Rect) {
    platform::move_to(window, frame);
}

/// The displays in global coordinates.
pub(crate) fn screens(app: &AppHandle) -> Vec<Screen> {
    let monitors = match app.available_monitors() {
        Ok(monitors) => monitors,
        Err(error) => {
            tracing::debug!(%error, "could not list the screens");
            return Vec::new();
        }
    };
    monitors
        .iter()
        .map(|monitor| {
            let rect = |x: i32, y: i32, width: u32, height: u32| Rect {
                x: f64::from(x),
                y: f64::from(y),
                width: f64::from(width),
                height: f64::from(height),
            };
            let (position, size, area) = (monitor.position(), monitor.size(), monitor.work_area());
            geometry::screen(
                rect(position.x, position.y, size.width, size.height),
                rect(
                    area.position.x,
                    area.position.y,
                    area.size.width,
                    area.size.height,
                ),
                monitor.scale_factor(),
                cfg!(target_os = "macos"),
            )
        })
        .collect()
}
