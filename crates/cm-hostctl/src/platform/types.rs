//! What the tools ask of the desktop and what it answers, the same on every platform.
//!
//! Coordinates are the platform's global input space: points with the origin at the top
//! left of the main display on macOS, physical pixels of the virtual screen on Windows
//! (the process is per-monitor DPI aware). Tools never mix the two: they only convert
//! between screenshot pixels and this space through a [`Frame`]'s bounds.

use std::fmt;

#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct Point {
    pub(crate) x: f64,
    pub(crate) y: f64,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct Rect {
    pub(crate) x: f64,
    pub(crate) y: f64,
    pub(crate) width: f64,
    pub(crate) height: f64,
}

impl Rect {
    pub(crate) fn contains(&self, point: Point) -> bool {
        point.x >= self.x
            && point.y >= self.y
            && point.x < self.x + self.width
            && point.y < self.y + self.height
    }

    pub(crate) fn center(&self) -> Point {
        Point {
            x: self.x + self.width / 2.0,
            y: self.y + self.height / 2.0,
        }
    }
}

#[derive(Debug, Clone, PartialEq)]
pub(crate) struct Display {
    pub(crate) id: u32,
    pub(crate) bounds: Rect,
    /// Physical pixels per unit of the global space (2.0 on a Retina display, 1.0 on Windows).
    pub(crate) scale: f64,
    pub(crate) is_main: bool,
}

#[derive(Debug, Clone, PartialEq)]
pub(crate) struct WindowInfo {
    pub(crate) id: u64,
    pub(crate) pid: u32,
    pub(crate) app: String,
    pub(crate) title: String,
    pub(crate) bounds: Rect,
    pub(crate) is_focused: bool,
    pub(crate) is_minimized: bool,
    pub(crate) is_on_screen: bool,
}

#[derive(Debug, Clone, PartialEq)]
pub(crate) struct AppInfo {
    pub(crate) pid: u32,
    pub(crate) name: String,
    /// Bundle id on macOS, AppUserModelID when known on Windows.
    pub(crate) id: Option<String>,
    /// The .app bundle on macOS, the executable on Windows.
    pub(crate) path: Option<String>,
    pub(crate) is_active: bool,
}

#[derive(Debug, Clone, PartialEq)]
pub(crate) enum CaptureTarget {
    Display(u32),
    Window(u64),
    Region(Rect),
}

/// Captured pixels, RGBA8, row-major, no padding.
pub(crate) struct Frame {
    pub(crate) width: u32,
    pub(crate) height: u32,
    pub(crate) rgba: Vec<u8>,
    /// The part of the global space the pixels cover.
    pub(crate) bounds: Rect,
}

impl fmt::Debug for Frame {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("Frame")
            .field("width", &self.width)
            .field("height", &self.height)
            .field("bounds", &self.bounds)
            .finish_non_exhaustive()
    }
}

#[derive(Debug, Clone, PartialEq)]
pub(crate) enum UiTarget {
    /// The application that has keyboard focus.
    Focused,
    App(u32),
    Window(u64),
}

/// An element seen by `ui_tree` or `ui_find`. The desktop keeps the native handles behind
/// these numbers for the whole connection, dropping the oldest beyond a few thousand.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub(crate) struct ElementRef(pub(crate) u64);

#[derive(Debug, Clone, PartialEq)]
pub(crate) struct UiNode {
    pub(crate) element: ElementRef,
    pub(crate) parent: Option<ElementRef>,
    pub(crate) depth: u32,
    /// Platform role, e.g. `AXButton` or `Button`.
    pub(crate) role: String,
    pub(crate) name: Option<String>,
    pub(crate) value: Option<String>,
    pub(crate) description: Option<String>,
    pub(crate) bounds: Option<Rect>,
    pub(crate) is_enabled: bool,
    pub(crate) is_focused: bool,
    pub(crate) is_selected: bool,
    /// Actions [`UiAction::Perform`] accepts here, e.g. `AXPress` or `Invoke`.
    pub(crate) actions: Vec<String>,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct TreeLimits {
    pub(crate) max_depth: u32,
    pub(crate) max_nodes: usize,
}

#[derive(Debug, Clone, PartialEq, Default)]
pub(crate) struct UiQuery {
    /// Case-insensitive substring of the name, value or description.
    pub(crate) text: Option<String>,
    /// Exact platform role.
    pub(crate) role: Option<String>,
}

#[derive(Debug, Clone, PartialEq)]
pub(crate) enum UiAction {
    /// The element's default action: press a button, open a menu item, toggle a box.
    Press,
    /// A named action from [`UiNode::actions`].
    Perform(String),
    SetValue(String),
    Focus,
    Select,
    Expand,
    Collapse,
    ScrollIntoView,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum MouseButton {
    Left,
    Right,
    Middle,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub(crate) struct Modifiers {
    pub(crate) shift: bool,
    pub(crate) control: bool,
    /// Option on macOS, Alt on Windows.
    pub(crate) alt: bool,
    /// Command on macOS, the Windows key on Windows.
    pub(crate) meta: bool,
}

#[derive(Debug, Clone, PartialEq)]
pub(crate) enum PointerAction {
    Move {
        to: Point,
    },
    Click {
        at: Point,
        button: MouseButton,
        count: u32,
        modifiers: Modifiers,
    },
    /// Press at the first point, move through the others, release at the last.
    Drag {
        path: Vec<Point>,
        button: MouseButton,
        duration_ms: u32,
        modifiers: Modifiers,
    },
    /// Lines (wheel notches); positive `dy` scrolls down, positive `dx` right.
    Scroll {
        at: Point,
        dx: i32,
        dy: i32,
    },
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Key {
    /// A character key, e.g. `s` in Cmd+S, mapped through the US layout.
    Character(char),
    Enter,
    Tab,
    Space,
    Backspace,
    Delete,
    Escape,
    Up,
    Down,
    Left,
    Right,
    Home,
    End,
    PageUp,
    PageDown,
    Insert,
    CapsLock,
    Function(u8),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct KeyCombo {
    pub(crate) modifiers: Modifiers,
    pub(crate) key: Key,
}

#[derive(Debug, Clone, PartialEq)]
pub(crate) enum AppTarget {
    /// The tools resolve names to pids themselves (`tools/targets.rs`).
    Pid(u32),
}

#[derive(Debug, Clone, PartialEq)]
pub(crate) struct LaunchRequest {
    /// A .app path or bundle id on macOS; an executable path or AppUserModelID on Windows.
    pub(crate) app: String,
    pub(crate) arguments: Vec<String>,
}

/// Only macOS gates the desktop behind permissions.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[cfg_attr(windows, allow(dead_code))]
pub(crate) enum Permission {
    ScreenRecording,
    Accessibility,
}

impl Permission {
    pub(crate) fn name(self) -> &'static str {
        match self {
            Self::ScreenRecording => "Screen Recording",
            Self::Accessibility => "Accessibility",
        }
    }
}

/// `None` where the platform has no such permission.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub(crate) struct Permissions {
    pub(crate) screen_recording: Option<bool>,
    pub(crate) accessibility: Option<bool>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct SystemInfo {
    /// e.g. "macOS 27.0" or "Windows 11 Pro 10.0.28000".
    pub(crate) os: String,
    pub(crate) machine: String,
}

#[derive(Debug, thiserror::Error)]
pub(crate) enum PlatformError {
    #[error("not available on this computer: {0}")]
    Unsupported(&'static str),
    #[error("this needs the {} permission for Claude Manager", .0.name())]
    #[cfg_attr(windows, allow(dead_code))]
    PermissionDenied(Permission),
    #[error("not found: {0}")]
    NotFound(String),
    #[error("element {0} is gone; read the interface again")]
    ElementGone(u64),
    #[error("{0}")]
    Failed(String),
    #[error(
        "this computer's screen session restarted after Claude Manager's background service \
         started, so the service can't see or control the screen; ask the user to restart it \
         (Claude Manager › MCP servers › Control this computer). Commands still work"
    )]
    #[cfg_attr(not(target_os = "macos"), allow(dead_code))]
    GuiSessionLost,
}
