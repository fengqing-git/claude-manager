//! Plain text on the general pasteboard.

#![allow(unsafe_code)]

use objc2_app_kit::{NSPasteboard, NSPasteboardTypeString};
use objc2_foundation::NSString;

use super::super::PlatformError;

pub(super) fn text() -> Option<String> {
    // SAFETY: NSPasteboardTypeString is an immutable constant AppKit initialises at load.
    let kind = unsafe { NSPasteboardTypeString };
    NSPasteboard::generalPasteboard()
        .stringForType(kind)
        .map(|text| text.to_string())
}

pub(super) fn set_text(text: &str) -> Result<(), PlatformError> {
    // SAFETY: as in `text`.
    let kind = unsafe { NSPasteboardTypeString };
    let pasteboard = NSPasteboard::generalPasteboard();
    pasteboard.clearContents();
    if pasteboard.setString_forType(&NSString::from_str(text), kind) {
        Ok(())
    } else {
        Err(PlatformError::Failed(
            "the clipboard did not take the text".to_owned(),
        ))
    }
}
