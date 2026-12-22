//! Whether the newest copy is the one in Linux. What the person copies there reaches this
//! computer's clipboard as plain text or an image alone. While nothing was copied here since,
//! the app in Linux still has the whole of it, bold text and links too, and a paste needs no
//! more than the keystroke.

use cm_desktop_wire::WindowId;
use cm_proto::ApiError;
use tokio::time::Instant;

use super::Engine;
use crate::desktop::host_clipboard::Change;

#[derive(Debug, Default)]
pub(super) struct NewestCopy {
    /// Linux still has what the person copied there last.
    is_in_linux: bool,
    /// The person did nothing since they pasted from this computer: a copy that comes now was
    /// on its way already, and the paste took its place in Linux.
    is_pasted_over: bool,
    /// This computer's clipboard as that copy came, or with it on it.
    clipboard: Option<Change>,
}

impl NewestCopy {
    /// The person copied in Linux.
    pub(super) fn made_in_linux(&mut self) {
        self.is_in_linux = !self.is_pasted_over;
    }

    /// Linux has a copy the person did not make, or none.
    pub(super) fn forget(&mut self) {
        self.is_in_linux = false;
    }

    /// This computer's clipboard went to Linux for a paste.
    pub(super) fn pasted_over(&mut self) {
        self.is_in_linux = false;
        self.is_pasted_over = true;
    }

    /// The person pressed something or typed in a window.
    pub(super) fn acted(&mut self) {
        self.is_pasted_over = false;
    }

    fn is_newest(&self, clipboard: Option<Change>) -> bool {
        self.is_in_linux && clipboard.is_some() && self.clipboard == clipboard
    }
}

impl Engine {
    /// This computer's clipboard as a copy of Linux comes, and again once the copy is on it.
    pub(in crate::desktop) fn clipboard_is_at(&mut self, change: Option<Change>) {
        self.newest_copy.clipboard = change;
    }

    /// Pastes what the person copied in this Linux, by the keystroke alone, if nothing was
    /// copied since: this computer's clipboard is still at `change`. False otherwise, and that
    /// clipboard is what to send ([`Self::paste`]).
    pub(in crate::desktop) fn paste_own_copy(
        &mut self,
        toplevel: WindowId,
        change: Option<Change>,
        is_plain: bool,
        now: Instant,
    ) -> Result<bool, ApiError> {
        if !self.toplevels.contains_key(&toplevel) {
            return Err(ApiError::not_found("desktop window", toplevel));
        }
        if !self.newest_copy.is_newest(change) {
            return Ok(false);
        }
        self.touched(toplevel, now);
        self.type_paste(is_plain);
        Ok(true)
    }
}
