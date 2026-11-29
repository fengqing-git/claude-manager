//! No clipboard outside macOS and Windows: copies reach the terminal unchanged instead.

use std::io;

pub(super) fn is_available() -> bool {
    false
}

pub(super) fn write(_text: &str) -> io::Result<()> {
    Err(io::Error::from(io::ErrorKind::Unsupported))
}
