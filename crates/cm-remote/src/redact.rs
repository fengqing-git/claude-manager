//! What `Debug` shows in place of what a message says.

use std::fmt;

/// Bytes or text as their length alone.
pub(crate) struct Length(pub usize);

impl fmt::Debug for Length {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(formatter, "<{} bytes>", self.0)
    }
}
