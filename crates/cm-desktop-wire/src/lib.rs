//! Messages between the display program inside an account's Linux (`cm-desktop-display`) and
//! the app's desktop windows on this computer, carried over the stdin and stdout of one SSH
//! exec channel.
//!
//! Each message is `[u32 LE header length][u32 LE payload length][JSON header][payload]`.
//! Frames carry their pixels as payload (one compressed block per changed rectangle); so do
//! sound, clipboard offers, copied images and chunks of sent files.
//! Everything Linux sends is untrusted: [`ToHost::validate`] checks a message against the
//! limits below before the app acts on it.

mod chooser;
mod codec;
mod message;
mod pixels;
mod scale;
mod sound;
mod transfer;

pub use chooser::{ListingError, MAX_CHOSEN_FOLDERS, MAX_LABEL_CHARS, MAX_LISTING_ENTRIES};
pub use codec::{Decoder, WireError, encode, encode_header};
pub use message::{
    CursorShape, Edge, FrameRect, PointerPoint, Role, ToGuest, ToHost, WindowAction, WindowId,
    WorkArea, is_claude_link, is_file_link, is_page_link, is_web_link,
};
pub use pixels::{PixelError, pack_rect, unpack_rect};
pub use scale::{SCALE_DENOMINATOR, whole_scale};
pub use sound::{MAX_SOUND_BYTES, MAX_SOUND_DELAY_MS, SOUND_FRAME_BYTES, SOUND_RATE};
pub use transfer::{
    CLIPBOARD_MIMES, ClipboardItem, FileRef, MAX_CLIPBOARD_IMAGE_BYTES, MAX_CLIPBOARD_OFFER_BYTES,
    MAX_FILE_BYTES, MAX_FILE_CHUNK, MAX_FILE_NAME_BYTES, MAX_PATH_BYTES, MAX_TRANSFER_FILES,
    is_absolute_clean, is_file_name,
};

/// Bumped when either side could misread the other.
pub const VERSION: u32 = 3;

/// The largest header: clipboard text is the big one, and JSON may write a byte of it as six.
pub const MAX_HEADER_LEN: usize = 16 << 20;
/// The largest payload: an uncompressed 5K frame with room to spare.
pub const MAX_PAYLOAD_LEN: usize = 96 << 20;
/// The widest or tallest buffer either side accepts, in pixels.
pub const MAX_BUFFER_SIDE: u32 = 16_384;
/// The most rectangles in one frame; more damage than this is sent as the whole buffer.
pub const MAX_FRAME_RECTS: usize = 256;
/// The most frames of one window that may wait for this computer at once: one being drawn
/// there while the next is made and sent.
pub const MAX_FRAMES_IN_FLIGHT: u32 = 2;
/// The highest scale Linux renders at; fractional ones (`scale_120`) go up to it too.
pub const MAX_SCALE: u32 = 4;
/// The most points of the pointer's way one `pointer_motion` carries besides its last.
pub const MAX_POINTER_TRAIL: usize = 64;
/// Window titles, in characters.
pub const MAX_TITLE_CHARS: usize = 1024;
/// Clipboard text in either direction, in bytes.
pub const MAX_CLIPBOARD_BYTES: usize = 2 << 20;
/// A link the app asks to open, in bytes.
pub const MAX_URL_BYTES: usize = 8 << 10;
/// Composed text from the input method, in bytes.
pub const MAX_TEXT_BYTES: usize = 64 << 10;
/// The most windows one session may have open at once.
pub const MAX_WINDOWS: usize = 64;
/// Claude Desktop's icon as Linux sends it, in bytes; its largest is 256 pixels (73 KB).
pub const MAX_APP_ICON_BYTES: usize = 1 << 20;
