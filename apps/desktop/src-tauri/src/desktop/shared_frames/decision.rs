//! Which channel messages go through shared memory instead of Tauri's own transfer.
#![cfg_attr(not(windows), allow(dead_code))]

use tauri::ipc::InvokeResponseBody;

use crate::desktop::is_desktop_window;

/// The smallest frame handed over in shared memory. Tauri sends a raw message below 1 KiB
/// inline in a script and anything larger through a `fetch` of `ipc.localhost`; the `fetch`
/// is the slow path this replaces, so the boundary is Tauri's own.
pub(super) const MIN_SHARED_BYTES: usize = 1024;

/// What the shell knows about the window and channel a message is for.
#[derive(Debug, Clone, Copy)]
pub(super) struct Gate {
    /// The switch is on.
    pub(super) enabled: bool,
    /// The window's page asked for shared buffers on this channel, and this WebView2 runtime
    /// has the interfaces they need.
    pub(super) ready: bool,
    /// Shared memory failed in a row, so this page is left on Tauri's transfer.
    pub(super) tripped: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Verdict {
    Share,
    Leave(Reason),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Reason {
    Disabled,
    NotDesktopWindow,
    NotRaw,
    TooSmall,
    NotReady,
    Tripped,
}

pub(super) fn judge(label: &str, body: &InvokeResponseBody, gate: Gate) -> Verdict {
    if !gate.enabled {
        return Verdict::Leave(Reason::Disabled);
    }
    if !is_desktop_window(label) {
        return Verdict::Leave(Reason::NotDesktopWindow);
    }
    let InvokeResponseBody::Raw(bytes) = body else {
        return Verdict::Leave(Reason::NotRaw);
    };
    if bytes.len() < MIN_SHARED_BYTES {
        return Verdict::Leave(Reason::TooSmall);
    }
    if !gate.ready {
        return Verdict::Leave(Reason::NotReady);
    }
    if gate.tripped {
        return Verdict::Leave(Reason::Tripped);
    }
    Verdict::Share
}

/// Whether a frame that could not be posted is still worth giving the page another way: not
/// when the webview left the app's own pages, nor when the page that wanted it is gone (it
/// loaded again or its channel is another now).
pub(super) fn is_worth_fetching(wrong_page: bool, channel_is_current: bool) -> bool {
    !wrong_page && channel_is_current
}

#[cfg(test)]
mod tests {
    use pretty_assertions::assert_eq;

    use super::*;

    const READY: Gate = Gate {
        enabled: true,
        ready: true,
        tripped: false,
    };

    fn raw(len: usize) -> InvokeResponseBody {
        InvokeResponseBody::Raw(vec![0; len])
    }

    #[test]
    fn shares_a_large_raw_message_of_a_desktop_window() {
        assert_eq!(
            judge("desktop-1", &raw(MIN_SHARED_BYTES), READY),
            Verdict::Share
        );
        assert_eq!(judge("desktop-7", &raw(2_400_000), READY), Verdict::Share);
    }

    #[test]
    fn leaves_other_windows_alone() {
        for label in ["main", "browser-1", "desktop", ""] {
            assert_eq!(
                judge(label, &raw(4096), READY),
                Verdict::Leave(Reason::NotDesktopWindow),
                "{label}"
            );
        }
    }

    #[test]
    fn leaves_json_and_small_messages_alone() {
        let json = InvokeResponseBody::Json("{\"type\":\"cursor\"}".repeat(500));
        assert_eq!(
            judge("desktop-1", &json, READY),
            Verdict::Leave(Reason::NotRaw)
        );
        assert_eq!(
            judge("desktop-1", &raw(MIN_SHARED_BYTES - 1), READY),
            Verdict::Leave(Reason::TooSmall)
        );
    }

    #[test]
    fn leaves_the_message_when_the_switch_is_off_or_the_runtime_is_old() {
        let off = Gate {
            enabled: false,
            ..READY
        };
        assert_eq!(
            judge("desktop-1", &raw(4096), off),
            Verdict::Leave(Reason::Disabled)
        );
        let old_runtime = Gate {
            ready: false,
            ..READY
        };
        assert_eq!(
            judge("desktop-1", &raw(4096), old_runtime),
            Verdict::Leave(Reason::NotReady)
        );
        let tripped = Gate {
            tripped: true,
            ..READY
        };
        assert_eq!(
            judge("desktop-1", &raw(4096), tripped),
            Verdict::Leave(Reason::Tripped)
        );
    }

    #[test]
    fn a_failed_frame_is_kept_only_for_the_app_page_still_waiting_for_it() {
        assert!(is_worth_fetching(false, true));
        assert!(!is_worth_fetching(true, true));
        assert!(!is_worth_fetching(false, false));
        assert!(!is_worth_fetching(true, false));
    }
}
