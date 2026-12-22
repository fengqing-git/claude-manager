use serde::{Deserialize, Serialize};

use crate::chooser::{self, ListingError};
use crate::scale::is_valid_scale;
use crate::sound::check_sound;
use crate::transfer::{self, ClipboardItem, FileRef};
use crate::{
    MAX_APP_ICON_BYTES, MAX_BUFFER_SIDE, MAX_CLIPBOARD_BYTES, MAX_CLIPBOARD_IMAGE_BYTES,
    MAX_FILE_BYTES, MAX_FILE_CHUNK, MAX_FRAME_RECTS, MAX_POINTER_TRAIL, MAX_SOUND_DELAY_MS,
    MAX_TEXT_BYTES, MAX_TITLE_CHARS, MAX_URL_BYTES, WireError,
};

/// A window inside Linux: a toplevel or one of its popups (menus, tooltips, dropdowns).
pub type WindowId = u32;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Role {
    Toplevel,
    Popup,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Edge {
    Top,
    Bottom,
    Left,
    Right,
    TopLeft,
    TopRight,
    BottomLeft,
    BottomRight,
}

/// What the app inside Linux asks of its window's frame on this computer.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "action", rename_all = "snake_case")]
pub enum WindowAction {
    /// A press in a draggable area: the window follows the pointer until it is released.
    Move,
    Resize {
        edge: Edge,
    },
    Minimize,
    Maximize,
    Unmaximize,
    Fullscreen,
    Unfullscreen,
    /// The app asks for its window to come forward (xdg-activation), e.g. after a second
    /// launch; the host decides whether to raise it or only ask for attention.
    Activate,
}

/// Pointer shapes, named as CSS names them.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum CursorShape {
    Default,
    ContextMenu,
    Help,
    Pointer,
    Progress,
    Wait,
    Cell,
    Crosshair,
    Text,
    VerticalText,
    Alias,
    Copy,
    Move,
    NoDrop,
    NotAllowed,
    Grab,
    Grabbing,
    EResize,
    NResize,
    NeResize,
    NwResize,
    SResize,
    SeResize,
    SwResize,
    WResize,
    EwResize,
    NsResize,
    NeswResize,
    NwseResize,
    ColResize,
    RowResize,
    AllScroll,
    ZoomIn,
    ZoomOut,
    /// The app hid the pointer.
    None,
}

/// One changed rectangle of a frame, in buffer pixels. Its pixels follow in the payload as
/// one LZ4 block ([`crate::pack_rect`]) of `len` bytes: BGRA, premultiplied, rows packed.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct FrameRect {
    pub x: u32,
    pub y: u32,
    pub width: u32,
    pub height: u32,
    pub len: u32,
}

/// The part of a screen its windows keep to, without the menu bar, the Dock or the taskbar, in
/// logical pixels.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct WorkArea {
    pub width: u32,
    pub height: u32,
}

/// Where the pointer was, in a window's logical pixels, and when, in milliseconds. The clock is
/// this computer's own: only differences between its times mean anything.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct PointerPoint {
    pub x: f64,
    pub y: f64,
    pub time: f64,
}

impl PointerPoint {
    fn is_finite(&self) -> bool {
        self.x.is_finite() && self.y.is_finite() && self.time.is_finite()
    }
}

/// From Linux to this computer.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum ToHost {
    /// The first message.
    Hello {
        version: u32,
        /// The installed Claude Desktop, as its package reports it.
        app_version: Option<String>,
        /// Linux can send its apps' sound and understands [`ToGuest::Sound`]. Missing from
        /// display programs before it, which are never sent that message.
        #[serde(default, skip_serializing_if = "std::ops::Not::not")]
        sound: bool,
    },
    /// A window appeared or its geometry changed, in logical pixels. A popup's position is
    /// relative to its parent's top-left corner; a toplevel's is always 0, 0.
    Window {
        id: WindowId,
        role: Role,
        parent: Option<WindowId>,
        x: i32,
        y: i32,
        width: u32,
        height: u32,
    },
    Title {
        id: WindowId,
        title: String,
    },
    /// Size limits of a toplevel in logical pixels; 0 means none.
    Limits {
        id: WindowId,
        min_width: u32,
        min_height: u32,
        max_width: u32,
        max_height: u32,
    },
    Request {
        id: WindowId,
        #[serde(flatten)]
        action: WindowAction,
    },
    /// The window is gone.
    Closed {
        id: WindowId,
    },
    /// New pixels of a window: `width` × `height` buffer pixels at `scale`, of which `rects`
    /// changed. At most `frames_in_flight` (from [`ToGuest::Hello`]) of a window's frames wait
    /// for their [`ToGuest::FrameDone`]; the next one waits for the oldest.
    Frame {
        id: WindowId,
        serial: u64,
        scale: u32,
        /// The exact scale in 120ths, `scale` being the next whole one up: sent whenever this
        /// computer's hello gave a `scale_120`, never otherwise.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        scale_120: Option<u32>,
        width: u32,
        height: u32,
        rects: Vec<FrameRect>,
    },
    Cursor {
        shape: CursorShape,
    },
    /// What the apps play, mixed, as the payload ([`crate::SOUND_RATE`]); silence is not sent.
    /// `position` is the number of its first frame on Linux's sound clock, which runs on through
    /// silence. Only sent to a computer whose hello takes `sound`, while [`ToGuest::Sound`] last
    /// said it is wanted.
    Sound {
        position: u64,
    },
    /// Where a text field that takes composed text has its caret, in the window's logical
    /// pixels; `active: false` when no such field has focus.
    TextInput {
        id: WindowId,
        active: bool,
        x: i32,
        y: i32,
        width: u32,
        height: u32,
    },
    /// The app copied text.
    Clipboard {
        text: String,
    },
    /// The app copied an image; its bytes (PNG) are the payload.
    ClipboardImage {
        mime: String,
    },
    /// The installed Claude Desktop's own icon, sent once after `hello`; its bytes (PNG) are
    /// the payload. This computer shows it in the Dock or taskbar.
    AppIcon {
        mime: String,
    },
    /// The app asked to open a link.
    OpenUrl {
        url: String,
    },
    /// The app asked to open a file of a shared folder with this computer's default app, or to
    /// show it in this computer's file manager (`reveal`). Linux's absolute path.
    OpenPath {
        path: String,
        reveal: bool,
    },
    /// The app asks the person to choose folders (the file chooser portal's `OpenFile` with
    /// `directory`); Linux waits for [`ToGuest::Chosen`] with the same `request`. Paths are
    /// Linux's: where the app suggests starting, and the user's home, where browsing Linux
    /// starts.
    ChooseFolders {
        request: u32,
        title: String,
        accept_label: Option<String>,
        multiple: bool,
        current_folder: Option<String>,
        home: String,
    },
    /// The app withdrew a request on its own; it needs no answer.
    ChooseClosed {
        request: u32,
    },
    /// The folders inside a Linux folder, for [`ToGuest::ListFolders`]: `path` as Linux
    /// resolved it, names in order, `truncated` when more did not fit.
    Folders {
        listing: u32,
        path: String,
        entries: Vec<String>,
        truncated: bool,
        error: Option<ListingError>,
    },
    /// Claude Desktop exited; the session ends after this.
    Exited {
        code: Option<i32>,
    },
}

/// From this computer to Linux.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum ToGuest {
    /// The first message: the screen windows open on, in logical pixels, and whether this
    /// computer shows apps dark, which Linux's apps follow.
    Hello {
        version: u32,
        scale: u32,
        output_width: u32,
        output_height: u32,
        dark: bool,
        /// How many frames of a window may wait for this computer at once. Linux takes the
        /// smaller of this and its own [`MAX_FRAMES_IN_FLIGHT`] (0 counts as 1), so a later app
        /// offering more still works. Missing from apps before it (1); a display program before
        /// it ignores it and sends one at a time.
        #[serde(default = "one_frame")]
        frames_in_flight: u32,
        /// The exact scale in 120ths (150 is 125 %), `scale` being the next whole one up: Linux
        /// renders at it, and a display program before it at `scale`. Only Windows sends it;
        /// missing (whole scales only) from macOS and from apps before it.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        scale_120: Option<u32>,
        /// What bounds new windows and menus; the app inside Linux is told only of the whole
        /// screen. Missing from apps before it, whose `output_width` and `output_height` were
        /// this part.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        work_area: Option<WorkArea>,
        /// This computer can play [`ToHost::Sound`]. Missing from apps before it, and where the
        /// windows are shown on somebody else's computer.
        #[serde(default, skip_serializing_if = "std::ops::Not::not")]
        sound: bool,
    },
    /// This computer switched between light and dark.
    Appearance {
        dark: bool,
    },
    /// The screen changed, or a window moved to a screen of another scale. `scale_120` and
    /// `work_area` as in [`ToGuest::Hello`].
    Output {
        scale: u32,
        width: u32,
        height: u32,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        scale_120: Option<u32>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        work_area: Option<WorkArea>,
    },
    /// Whether Linux's sound is played here now, and how long after Linux sends it it is heard,
    /// which Linux tells its apps so that their pictures keep in step. None is wanted until the
    /// first of these. Only sent to a display program whose hello says `sound`.
    Sound {
        wanted: bool,
        delay_ms: u32,
    },
    /// The size and state of a toplevel's window on this computer, in logical pixels.
    Configure {
        id: WindowId,
        width: u32,
        height: u32,
        activated: bool,
        maximized: bool,
        fullscreen: bool,
    },
    /// The person closed the window.
    CloseRequest {
        id: WindowId,
    },
    /// The frame with this serial is on screen (or will never be): it no longer counts as in
    /// flight. Each frame is answered once, in the order sent.
    FrameDone {
        id: WindowId,
        serial: u64,
    },
    /// Where the pointer is now, in the window's logical pixels, and `time`, when it got there
    /// ([`PointerPoint::time`]). `trail` holds the points it really passed since the message
    /// before, oldest first; Linux moves through them as far apart as their times are. A
    /// display program before them goes to `x`, `y` at once; both are missing from apps before
    /// them.
    PointerMotion {
        id: WindowId,
        x: f64,
        y: f64,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        time: Option<f64>,
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        trail: Vec<PointerPoint>,
    },
    PointerLeave {
        id: WindowId,
    },
    /// `button` is a Linux button code (`BTN_LEFT` 0x110 …).
    PointerButton {
        id: WindowId,
        button: u32,
        pressed: bool,
    },
    /// In logical pixels; `discrete` for a mouse wheel's notches rather than a trackpad.
    Scroll {
        id: WindowId,
        dx: f64,
        dy: f64,
        discrete: bool,
    },
    /// `code` is a Linux key code (`KEY_A` 30 …) of the US layout Linux uses. `time` is when
    /// the person did it, on the clock of [`PointerPoint::time`]: Linux hands keys and composed
    /// text on as far apart as that. Missing from apps before it and from keys the app presses
    /// itself; a display program before it hands them on as they come.
    Key {
        code: u32,
        pressed: bool,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        time: Option<f64>,
    },
    KeyboardFocus {
        id: Option<WindowId>,
    },
    /// Text the input method is composing; empty ends the composition. Byte offsets. `time` as
    /// in [`ToGuest::Key`].
    Preedit {
        text: String,
        cursor_begin: i32,
        cursor_end: i32,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        time: Option<f64>,
    },
    /// Text the input method finished. `time` as in [`ToGuest::Key`].
    Commit {
        text: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        time: Option<f64>,
    },
    /// What the person pastes, sent just before the paste keystroke.
    ClipboardSet {
        text: String,
    },
    /// Show Claude Desktop's window again, as launching it a second time does.
    Activate,
    /// Hand Claude Desktop a `claude://` link, as the desktop's link handler would: the
    /// return of a sign-in that finished in the account's browser.
    OpenUri {
        url: String,
    },
    /// Open a web page (http or https), or a file of a shared folder (`file://`), in the
    /// session's app, as a new tab. Only a session of Google Chrome is sent it.
    OpenPage {
        url: String,
    },
    /// What the person pastes, sent just before the paste keystroke: clipboard data whose bytes
    /// follow in the payload in the order of `items`, and files offered as a URI list.
    ClipboardOffer {
        items: Vec<ClipboardItem>,
        files: Vec<FileRef>,
    },
    /// A file sent for a paste or drop follows in `file_chunk` messages; Linux keeps it in a
    /// folder of this session's own.
    FileBegin {
        transfer: u32,
        name: String,
        size: u64,
    },
    /// The next bytes of a sent file, as the payload.
    FileChunk {
        transfer: u32,
    },
    /// All of a sent file's bytes arrived.
    FileEnd {
        transfer: u32,
    },
    /// The person cancelled; Linux deletes what it got.
    FileAbort {
        transfer: u32,
    },
    /// Files are dragged over a window, in its logical pixels.
    DragEnter {
        id: WindowId,
        x: f64,
        y: f64,
    },
    DragMotion {
        id: WindowId,
        x: f64,
        y: f64,
    },
    DragLeave {
        id: WindowId,
    },
    /// The files were dropped; sent ones arrived before this message.
    DragDrop {
        id: WindowId,
        x: f64,
        y: f64,
        files: Vec<FileRef>,
    },
    /// The person's answer to [`ToHost::ChooseFolders`], as Linux's absolute paths; none when
    /// they cancelled.
    Chosen {
        request: u32,
        folders: Vec<String>,
    },
    /// Lists the folders inside a Linux folder while a chooser is open; answered by
    /// [`ToHost::Folders`] with the same `listing`.
    ListFolders {
        listing: u32,
        path: String,
    },
}

impl ToHost {
    /// Checks the limits of a message from Linux. Frames are checked against their payload
    /// here; their pixels when they are unpacked.
    pub fn validate(&self, payload_len: usize) -> Result<(), WireError> {
        let invalid = |reason: &'static str| Err(WireError::Invalid(reason));
        match self {
            Self::Frame {
                scale,
                scale_120,
                width,
                height,
                rects,
                ..
            } => {
                if !is_valid_scale(*scale, *scale_120) {
                    return invalid("frame scale out of range");
                }
                if *width == 0
                    || *height == 0
                    || *width > MAX_BUFFER_SIDE
                    || *height > MAX_BUFFER_SIDE
                {
                    return invalid("frame size out of range");
                }
                if rects.is_empty() || rects.len() > MAX_FRAME_RECTS {
                    return invalid("frame rectangle count out of range");
                }
                let mut total: u64 = 0;
                let mut area: u64 = 0;
                for rect in rects {
                    let right = u64::from(rect.x) + u64::from(rect.width);
                    let bottom = u64::from(rect.y) + u64::from(rect.height);
                    if rect.width == 0
                        || rect.height == 0
                        || right > u64::from(*width)
                        || bottom > u64::from(*height)
                    {
                        return invalid("frame rectangle outside the buffer");
                    }
                    total += u64::from(rect.len);
                    area += u64::from(rect.width) * u64::from(rect.height);
                }
                if total != payload_len as u64 {
                    return invalid("frame payload length mismatch");
                }
                // Overlapping rectangles would let a small payload unpack into far more pixels
                // than the frame holds.
                if area > u64::from(*width) * u64::from(*height) {
                    return invalid("frame rectangles cover more than the buffer");
                }
                Ok(())
            }
            Self::ClipboardImage { mime } => {
                if mime != "image/png" {
                    return invalid("copied image not PNG");
                }
                if payload_len == 0 || payload_len > MAX_CLIPBOARD_IMAGE_BYTES {
                    return invalid("copied image size out of range");
                }
                Ok(())
            }
            Self::AppIcon { mime } => {
                if mime != "image/png" {
                    return invalid("app icon not PNG");
                }
                if payload_len == 0 || payload_len > MAX_APP_ICON_BYTES {
                    return invalid("app icon size out of range");
                }
                Ok(())
            }
            Self::Sound { position } => check_sound(*position, payload_len),
            _ if payload_len != 0 => {
                invalid("only frames, sound, copied images and the app icon carry a payload")
            }
            Self::Window { width, height, .. } => {
                if *width > MAX_BUFFER_SIDE || *height > MAX_BUFFER_SIDE {
                    return invalid("window size out of range");
                }
                Ok(())
            }
            Self::Title { title, .. } if title.chars().count() > MAX_TITLE_CHARS => {
                invalid("title too long")
            }
            Self::Clipboard { text } if text.len() > MAX_CLIPBOARD_BYTES => {
                invalid("clipboard text too long")
            }
            Self::OpenUrl { url } if url.len() > MAX_URL_BYTES => invalid("link too long"),
            Self::OpenPath { path, .. } if !crate::is_absolute_clean(path) => {
                invalid("path to open not absolute and clean")
            }
            Self::ChooseFolders {
                title,
                accept_label,
                current_folder,
                home,
                ..
            } => chooser::check_request(
                title,
                accept_label.as_deref(),
                current_folder.as_deref(),
                home,
            ),
            Self::Folders {
                path,
                entries,
                error,
                ..
            } => chooser::check_listing(path, entries, *error),
            Self::Hello { app_version, .. }
                if app_version
                    .as_ref()
                    .is_some_and(|version| version.len() > 128) =>
            {
                invalid("version too long")
            }
            _ => Ok(()),
        }
    }
}

impl ToGuest {
    /// Checks what may ride along with a message from this computer: only clipboard offers
    /// and file chunks carry a payload.
    pub fn validate_payload(&self, payload_len: usize) -> Result<(), WireError> {
        match self {
            Self::ClipboardOffer { items, .. } => transfer::check_items(items, payload_len),
            Self::FileChunk { .. } if payload_len == 0 || payload_len > MAX_FILE_CHUNK => {
                Err(WireError::Invalid("file chunk size out of range"))
            }
            Self::FileChunk { .. } => Ok(()),
            _ if payload_len != 0 => Err(WireError::Invalid(
                "only clipboard offers and file chunks carry a payload",
            )),
            _ => Ok(()),
        }
    }

    /// Checks the limits of a message from this computer.
    pub fn validate(&self) -> Result<(), WireError> {
        let invalid = |reason: &'static str| Err(WireError::Invalid(reason));
        match self {
            Self::Hello {
                scale, scale_120, ..
            }
            | Self::Output {
                scale, scale_120, ..
            } if !is_valid_scale(*scale, *scale_120) => invalid("scale out of range"),
            Self::Sound { delay_ms, .. } if *delay_ms > MAX_SOUND_DELAY_MS => {
                invalid("sound delay out of range")
            }
            Self::Preedit { text, .. } | Self::Commit { text, .. }
                if text.len() > MAX_TEXT_BYTES =>
            {
                invalid("composed text too long")
            }
            Self::Key { time, .. } | Self::Preedit { time, .. } | Self::Commit { time, .. }
                if time.is_some_and(|time| !time.is_finite()) =>
            {
                invalid("time of a key not finite")
            }
            Self::ClipboardSet { text } if text.len() > MAX_CLIPBOARD_BYTES => {
                invalid("clipboard text too long")
            }
            Self::OpenUri { url } if !is_claude_link(url) => invalid("not a claude:// link"),
            Self::OpenPage { url } if !is_page_link(url) => invalid("not a web or file link"),
            Self::Chosen { folders, .. } => chooser::check_chosen(folders),
            Self::ListFolders { path, .. } => chooser::check_list(path),
            Self::ClipboardOffer { files, .. } => transfer::check_files(files),
            Self::DragDrop { files, x, y, .. } => {
                if !x.is_finite() || !y.is_finite() {
                    return invalid("drop position not finite");
                }
                transfer::check_files(files)
            }
            Self::DragEnter { x, y, .. } | Self::DragMotion { x, y, .. }
                if !x.is_finite() || !y.is_finite() =>
            {
                invalid("drag position not finite")
            }
            Self::FileBegin { name, size, .. } => {
                if !transfer::is_file_name(name) {
                    return invalid("sent file name not plain");
                }
                if *size > MAX_FILE_BYTES {
                    return invalid("sent file too large");
                }
                Ok(())
            }
            Self::PointerMotion {
                x, y, time, trail, ..
            } => {
                let now = PointerPoint {
                    x: *x,
                    y: *y,
                    time: time.unwrap_or(0.0),
                };
                if !now.is_finite() || !trail.iter().all(PointerPoint::is_finite) {
                    return invalid("pointer position not finite");
                }
                if trail.len() > MAX_POINTER_TRAIL {
                    return invalid("pointer trail too long");
                }
                if time.is_none() && !trail.is_empty() {
                    return invalid("pointer trail without a time");
                }
                Ok(())
            }
            Self::Scroll { dx, dy, .. } if !dx.is_finite() || !dy.is_finite() => {
                invalid("scroll amount not finite")
            }
            _ => Ok(()),
        }
    }
}

/// A `claude://` link of sane length without control characters or spaces.
pub fn is_claude_link(url: &str) -> bool {
    url.len() <= MAX_URL_BYTES
        && url
            .get(..9)
            .is_some_and(|scheme| scheme.eq_ignore_ascii_case("claude://"))
        && url.len() > 9
        && !url.chars().any(|c| c.is_control() || c.is_whitespace())
}

/// An `http://` or `https://` link that names a host, of sane length, without control
/// characters or spaces.
pub fn is_web_link(url: &str) -> bool {
    url.len() <= MAX_URL_BYTES
        && ["http://", "https://"].into_iter().any(|scheme| {
            url.get(..scheme.len())
                .is_some_and(|start| start.eq_ignore_ascii_case(scheme))
                && url[scheme.len()..]
                    .chars()
                    .next()
                    .is_some_and(|first| !matches!(first, '/' | '?' | '#'))
        })
        && !url.chars().any(|c| c.is_control() || c.is_whitespace())
}

/// A `file:///` link of sane length: no host, query or fragment, and a path that is absolute
/// and clean once percent-decoded. Which files may be opened is for each side to check.
pub fn is_file_link(url: &str) -> bool {
    let Some(path) = url.strip_prefix("file://") else {
        return false;
    };
    url.len() <= MAX_URL_BYTES
        && path.starts_with('/')
        && !path.contains(['?', '#', '\\'])
        && !path.chars().any(|c| c.is_control() || c.is_whitespace())
        && percent_decoded(path).is_some_and(|path| crate::is_absolute_clean(&path))
}

/// What Google Chrome may be given to open.
pub fn is_page_link(url: &str) -> bool {
    is_web_link(url) || is_file_link(url)
}

/// `None` for a broken escape, an escaped `/` and anything that is not UTF-8.
fn percent_decoded(path: &str) -> Option<String> {
    let mut decoded = Vec::with_capacity(path.len());
    let mut bytes = path.bytes();
    while let Some(byte) = bytes.next() {
        if byte != b'%' {
            decoded.push(byte);
            continue;
        }
        let mut digit = || char::from(bytes.next()?).to_digit(16);
        let value = u8::try_from(digit()? * 16 + digit()?).ok()?;
        if value == b'/' {
            return None;
        }
        decoded.push(value);
    }
    String::from_utf8(decoded).ok()
}

#[cfg(test)]
#[path = "message_tests.rs"]
mod tests;

fn one_frame() -> u32 {
    1
}
