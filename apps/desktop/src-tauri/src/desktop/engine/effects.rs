//! What the engine asks of the session: messages for Linux, the native windows and the pages.

use cm_desktop_wire::{CursorShape, ListingError, Role, ToGuest, WindowAction, WindowId, WorkArea};
use cm_proto::PluginGrant;
use serde::Serialize;

use crate::desktop::sound::Piece;

/// Logical pixels, width by height.
pub(in crate::desktop) type Size = (u32, u32);

/// Something the session does because of what happened.
#[derive(Debug, PartialEq)]
pub(in crate::desktop) enum Effect {
    Guest(ToGuest),
    /// A message to Linux already encoded, because it might not encode (a large paste).
    Encoded(Vec<u8>),
    Native(WindowId, Native),
    Page(WindowId, PageMessage),
    /// A frame of a surface (the second id) as its toplevel's page receives it.
    Frame(WindowId, WindowId, Vec<u8>),
    /// What the app plays, for the one page that is to be heard.
    Sound(Piece),
    /// Text Linux copied right after the person's input, for the clipboard if they allow it.
    Clipboard(String),
    /// A PNG Linux copied, likewise.
    ClipboardImage(Vec<u8>),
    /// Claude Desktop's own icon (PNG, unchecked beyond its size), for the Dock or taskbar.
    AppIcon(Vec<u8>),
    /// An http(s) link to open in the account's browser.
    OpenUrl(String),
    /// A file in Linux to open (or show, with `reveal`) on this computer; unchecked.
    OpenPath {
        path: String,
        reveal: bool,
    },
    /// The first window appeared.
    Running,
    /// Linux said that the app is over: the session ends as soon as Linux is done.
    Leaving,
    /// Bring the session's main window forward: the person just came back from signing in.
    Raise,
    /// Show the folder picker in a toplevel's page.
    Pick(WindowId, Chooser),
    /// Linux listed one of its folders for the picker.
    Folders(u32, Listing),
}

/// What Claude Desktop asked for when it wanted folders.
#[derive(Debug, Clone, PartialEq)]
pub(in crate::desktop) struct Chooser {
    pub(in crate::desktop) request: u32,
    pub(in crate::desktop) title: String,
    pub(in crate::desktop) accept_label: Option<String>,
    pub(in crate::desktop) multiple: bool,
    /// Linux paths: where the app suggests starting, and the user's home.
    pub(in crate::desktop) current_folder: Option<String>,
    pub(in crate::desktop) home: String,
}

/// A Linux folder's folders, as Linux listed them (checked by the wire).
#[derive(Debug, Clone, PartialEq)]
pub(in crate::desktop) struct Listing {
    pub(in crate::desktop) path: String,
    pub(in crate::desktop) entries: Vec<String>,
    pub(in crate::desktop) truncated: bool,
    pub(in crate::desktop) error: Option<ListingError>,
}

/// What a toplevel's native window should do.
#[derive(Debug, PartialEq)]
pub(in crate::desktop) enum Native {
    /// In logical pixels, before fitting the screen; with the focus, or only asking for
    /// attention. `awaited`: the window the person asked for while there was none, which they
    /// may still be waiting for in this app after the focus allowed passed (a first install
    /// takes minutes).
    Create {
        width: u32,
        height: u32,
        focus: bool,
        awaited: bool,
    },
    /// Linux wants the window seen, but the person is elsewhere.
    Attention,
    Resize {
        width: u32,
        height: u32,
    },
    Title(String),
    Limits {
        min: Option<Size>,
        max: Option<Size>,
    },
    Act(WindowAction),
    Destroy,
}

/// JSON for a toplevel's page.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub(in crate::desktop) enum PageMessage {
    Surface {
        id: WindowId,
        role: Role,
        parent: Option<WindowId>,
        x: i32,
        y: i32,
        width: u32,
        height: u32,
    },
    Closed {
        id: WindowId,
    },
    Cursor {
        shape: CursorShape,
    },
    TextInput {
        id: WindowId,
        active: bool,
        x: i32,
        y: i32,
        width: u32,
        height: u32,
    },
    Focus {
        focused: bool,
    },
    /// The strip above Linux's window, in logical pixels.
    Inset {
        #[serde(rename = "topInset")]
        top_inset: u32,
        /// The window's own buttons lie in it, at its left end.
        #[serde(rename = "hasButtons")]
        has_buttons: bool,
        /// Its size does not tell the page: a maximized window may cover the whole screen too.
        #[serde(rename = "isFullscreen")]
        is_fullscreen: bool,
    },
    /// Someone else operates this computer: the page draws the app's bar in the strip. Without
    /// `grant`, it is over.
    Session {
        grant: Option<Box<PluginGrant>>,
        language: &'static str,
        platform: &'static str,
    },
    /// In a linked window, the bar that stands there for good: Linux runs on the computer of
    /// `label`, which fits between quotation marks.
    Linked {
        label: String,
        language: &'static str,
        platform: &'static str,
    },
    /// The app in Linux makes sound now, or is muted: what the page's mute button shows.
    Sound {
        audible: bool,
        muted: bool,
        language: &'static str,
        platform: &'static str,
    },
    /// Claude Desktop wants folders: the page shows the picker for `request`.
    Picker {
        request: u32,
        title: String,
        #[serde(rename = "acceptLabel")]
        accept_label: Option<String>,
        multiple: bool,
        language: &'static str,
        platform: &'static str,
    },
    /// The picker of `request` is answered or withdrawn.
    PickerClosed {
        request: u32,
    },
}

/// The screen Linux renders for, as `hello` and `output` tell it: the whole scale, the exact one
/// in 120ths that Linux renders at instead (from Windows only), and in logical pixels all of the
/// screen and the work area new windows keep to.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(in crate::desktop) struct Screen {
    pub(in crate::desktop) scale: u32,
    pub(in crate::desktop) scale_120: Option<u32>,
    pub(in crate::desktop) width: u32,
    pub(in crate::desktop) height: u32,
    pub(in crate::desktop) work_area: WorkArea,
}

/// A toplevel's native window as the session last saw it, in logical pixels.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(in crate::desktop) struct NativeState {
    pub(in crate::desktop) width: u32,
    pub(in crate::desktop) height: u32,
    pub(in crate::desktop) activated: bool,
    pub(in crate::desktop) maximized: bool,
    pub(in crate::desktop) fullscreen: bool,
    /// The strip above Linux's window now; not part of what Linux is told.
    pub(in crate::desktop) top_inset: u32,
    /// The window's own buttons lie in the strip (macOS, but for full screen).
    pub(in crate::desktop) has_buttons: bool,
}

impl NativeState {
    /// The strip as the page hears of it.
    pub(in crate::desktop) fn strip(self) -> PageMessage {
        PageMessage::Inset {
            top_inset: self.top_inset,
            has_buttons: self.has_buttons,
            is_fullscreen: self.fullscreen,
        }
    }
}
