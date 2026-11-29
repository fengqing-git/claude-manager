//! WebKit never tells macOS that the caret of the text being composed moved
//! (`invalidateCharacterCoordinates`), so the input method's candidate window would follow
//! Linux's caret only at the next keystroke. Shortly after a page learns of a new caret, the
//! shell says it for WebKit, when that window has the keyboard. Nothing to do elsewhere.

use std::time::Duration;

use cm_desktop_wire::WindowId;
use tauri::{AppHandle, WebviewWindow};
use tokio::time::Instant;

use super::engine::PageMessage;

/// Carets that move in a burst are told once.
const DELAY: Duration = Duration::from_millis(30);

#[derive(Debug, Default)]
pub(super) struct CaretRefresh {
    last: Option<(WindowId, PageMessage)>,
    due: Option<(WindowId, Instant)>,
}

impl CaretRefresh {
    /// A page was sent `message`, a `text_input`; a different one than before is told soon.
    pub(super) fn sent(&mut self, toplevel: WindowId, message: &PageMessage, now: Instant) {
        if !cfg!(target_os = "macos") || !matches!(message, PageMessage::TextInput { .. }) {
            return;
        }
        let caret = (toplevel, message.clone());
        if self.last.as_ref() == Some(&caret) {
            return;
        }
        self.last = Some(caret);
        self.due = Some((toplevel, now + DELAY));
    }

    pub(super) fn due_at(&self) -> Option<Instant> {
        self.due.map(|(_, at)| at)
    }

    /// The toplevel whose caret is to be told now.
    pub(super) fn take_due(&mut self) -> Option<WindowId> {
        self.due.take().map(|(toplevel, _)| toplevel)
    }
}

/// Tells macOS the caret moved, if `window` is the key window.
#[cfg(target_os = "macos")]
pub(super) fn refresh(app: &AppHandle, window: &WebviewWindow) {
    if !window.is_focused().unwrap_or(false) {
        return;
    }
    let scheduled = app.run_on_main_thread(|| {
        let Some(main_thread) = objc2::MainThreadMarker::new() else {
            return;
        };
        // The key window's first responder: the web view of the desktop window.
        if let Some(context) = objc2_app_kit::NSTextInputContext::currentInputContext(main_thread) {
            context.invalidateCharacterCoordinates();
        }
    });
    if let Err(error) = scheduled {
        tracing::debug!(%error, "could not tell the input method that the caret moved");
    }
}

#[cfg(not(target_os = "macos"))]
pub(super) fn refresh(_: &AppHandle, _: &WebviewWindow) {}

#[cfg(test)]
mod tests {
    use super::*;

    fn caret(x: i32) -> PageMessage {
        PageMessage::TextInput {
            id: 1,
            active: true,
            x,
            y: 10,
            width: 1,
            height: 16,
        }
    }

    #[tokio::test(start_paused = true)]
    async fn tells_a_moved_caret_once_after_a_moment() {
        let mut refresh = CaretRefresh::default();
        refresh.sent(1, &PageMessage::Focus { focused: true }, Instant::now());
        assert_eq!(refresh.due_at(), None, "only carets");
        refresh.sent(1, &caret(5), Instant::now());
        if !cfg!(target_os = "macos") {
            assert_eq!(refresh.due_at(), None, "nothing to tell elsewhere");
            return;
        }
        assert_eq!(refresh.due_at(), Some(Instant::now() + DELAY));
        assert_eq!(refresh.take_due(), Some(1));
        assert_eq!(refresh.take_due(), None);
        refresh.sent(1, &caret(5), Instant::now());
        assert_eq!(refresh.due_at(), None, "the same caret again");
        refresh.sent(1, &caret(6), Instant::now());
        refresh.sent(1, &caret(7), Instant::now());
        assert_eq!(refresh.take_due(), Some(1), "a burst, told once");
        assert_eq!(refresh.take_due(), None);
    }
}
