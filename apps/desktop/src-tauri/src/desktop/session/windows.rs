//! The session's native windows: their events, their state for Linux, and bringing them up.

use cm_desktop_wire::WindowId;
use tauri::{Manager, Theme, WebviewWindow};
use tokio::time::Instant;

use super::{OUTPUT_CHECK_DELAY, Session};
use crate::desktop::native::{self, NativeEvent, NativeEventKind};
use crate::linked_window::trust;

impl Session {
    pub(super) fn open_again(&mut self) {
        if self.windows.is_empty() {
            // Before Linux runs there is nothing to show yet. Google Chrome's display program
            // opens no window beside one that is there or on its way.
            if self.is_ready && !self.engine.bring_back(Instant::now()) {
                self.engine.activate();
            }
            return;
        }
        self.engine.asked_with_windows(Instant::now());
        self.raise_all();
    }

    /// Brings the windows there are to the front, the one last used on top.
    pub(super) fn raise_all(&mut self) {
        if !self.may_come_forward() {
            return;
        }
        let last = self.last_focused.filter(|id| self.windows.contains_key(id));
        for (id, shown) in &self.windows {
            if Some(*id) != last {
                native::bring_to_front(&shown.window);
            }
        }
        if let Some(window) = last.and_then(|id| self.window(id)) {
            native::bring_to_front(window);
        }
    }

    /// One of this app's windows has the focus; for a desktop helper, Claude Manager counts
    /// as this app (the person opened the desktop app there and waits).
    pub(super) fn app_is_in_front(&self) -> bool {
        let is_own = self
            .app
            .webview_windows()
            .values()
            .any(|window| crate::focus::has_focus(&window.as_ref().window()));
        #[cfg(target_os = "macos")]
        if !is_own && let Some(host) = self.helper_host() {
            return host.is_main_in_front();
        }
        is_own
    }

    /// Whether the session's windows may come forward at all. In a linked window the other end
    /// decides when things happen, so nothing there takes the keyboard from another program: they
    /// come forward only from one of this program's windows.
    pub(super) fn may_come_forward(&self) -> bool {
        !trust::is_guarded() || self.app_is_in_front()
    }

    /// A window is about to come forward with the focus: a desktop helper first has to become
    /// the active app.
    pub(super) fn want_focus(&self) {
        #[cfg(target_os = "macos")]
        if let Some(host) = self.helper_host() {
            host.want_focus(&self.app);
        }
    }

    #[cfg(target_os = "macos")]
    fn helper_host(
        &self,
    ) -> Option<tauri::State<'_, std::sync::Arc<crate::desktop::helper::HelperHost>>> {
        self.app.try_state()
    }

    /// The window last in front, or the oldest one.
    pub(super) fn raise_main(&self) {
        if !self.may_come_forward() {
            return;
        }
        let main = self
            .last_focused
            .filter(|id| self.windows.contains_key(id))
            .or_else(|| self.windows.keys().min().copied());
        if let Some(window) = main.and_then(|id| self.window(id)) {
            self.want_focus();
            native::bring_to_front(window);
        }
    }

    pub(super) fn window(&self, toplevel: WindowId) -> Option<&WebviewWindow> {
        self.windows.get(&toplevel).map(|shown| &shown.window)
    }

    pub(super) fn native_event(&mut self, event: NativeEvent) {
        let NativeEvent {
            toplevel,
            generation,
            kind,
        } = event;
        // A window the session closed itself (or an earlier one of the toplevel) says nothing.
        if self
            .windows
            .get(&toplevel)
            .is_none_or(|shown| shown.generation != generation)
        {
            return;
        }
        let now = Instant::now();
        match kind {
            NativeEventKind::Drag(drag) => self.drag(toplevel, drag, now),
            NativeEventKind::Resized => self.read_state(toplevel),
            NativeEventKind::Rescaled => {
                // Windows draws the window's icons at the new scale's sizes.
                #[cfg(windows)]
                if let Some(window) = self.window(toplevel).cloned() {
                    let (app, key) = (self.app.clone(), self.key());
                    let _ = self.app.run_on_main_thread(move || {
                        crate::desktop::icon_store::dress_window_now(&app, key, &window);
                    });
                }
                self.read_state(toplevel);
                self.schedule_output_check();
            }
            NativeEventKind::Moved => self.schedule_output_check(),
            NativeEventKind::Focused(is_focused) => {
                self.engine.focus(toplevel, is_focused);
                self.read_state(toplevel);
                if is_focused {
                    self.last_focused = Some(toplevel);
                    self.schedule_output_check();
                }
            }
            NativeEventKind::CloseRequested => self.engine.close_requested(toplevel, now),
            NativeEventKind::Theme(theme) => {
                if let Some(window) = self.window(toplevel) {
                    native::follow_theme(window, self.kind, theme);
                }
                self.engine.appearance(theme == Theme::Dark);
            }
            // Gone without the session closing it: closed here, whatever Linux does.
            NativeEventKind::Destroyed => {
                if let Some(shown) = self.windows.remove(&toplevel) {
                    self.channels.remove(&toplevel);
                    self.sessions().remove_route(shown.window.label());
                    self.engine.abandon(toplevel);
                    self.sound_detached(toplevel);
                    self.cancel_uploads(Some(toplevel));
                }
            }
        }
    }

    pub(super) fn read_state(&mut self, toplevel: WindowId) {
        if self
            .windows
            .get(&toplevel)
            .is_some_and(|shown| shown.are_limits_held)
        {
            self.apply_limits(toplevel);
        }
        let has_bar = self.has_bar();
        let state = self
            .window(toplevel)
            .and_then(|window| native::read_state(window, has_bar));
        if let Some(mut state) = state {
            // The focus events are right on every system; the window's own flag is not on
            // Windows once WebView2 holds the keyboard.
            state.activated = self.engine.focused() == Some(toplevel);
            self.engine.native_state(toplevel, state, Instant::now());
        }
    }

    pub(super) fn schedule_output_check(&mut self) {
        self.output_due
            .get_or_insert_with(|| Instant::now() + OUTPUT_CHECK_DELAY);
    }

    /// Linux renders for the screen of the window in front.
    pub(super) fn check_output(&mut self) {
        let window = self
            .engine
            .focused()
            .or(self.last_focused)
            .and_then(|id| self.window(id))
            .or_else(|| self.windows.values().next().map(|shown| &shown.window));
        if let Some(window) = window {
            let screen = native::output_near(&self.app, Some(window));
            self.engine.output(screen);
        }
    }
}
