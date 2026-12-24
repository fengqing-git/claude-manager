//! What happens on this computer: the pages attaching and drawing, the person's input, and
//! the native windows changing.

use std::time::Duration;

use cm_desktop_wire::{ToGuest, WindowAction, WindowId};
use cm_proto::ApiError;
use tokio::time::Instant;

use super::{Effect, Engine, Native, NativeState, PageMessage, Toplevel};
use crate::desktop::frame_stats::PageTiming;
use crate::desktop::input::PageInput;

/// Keys Linux may see held at once; more is a confused page.
const MAX_KEYS_DOWN: usize = 64;
/// A close request again this long after the first, with the window still open, closes it
/// here: Linux had its chance.
const CLOSE_PATIENCE: Duration = Duration::from_secs(2);

impl Engine {
    /// A toplevel's page started listening: it gets its surfaces and state, and frames go to it
    /// from now on. A page that loaded again lost what it drew, so Linux draws it all again.
    pub(in crate::desktop) fn attach(&mut self, toplevel: WindowId, now: Instant) -> bool {
        let Some(state) = self
            .toplevels
            .get_mut(&toplevel)
            .filter(|state| !state.is_abandoned)
        else {
            return false;
        };
        let is_again = state.was_attached;
        state.is_attached = true;
        state.was_attached = true;
        let configured = state.configured;
        let members = self.surfaces.subtree(toplevel);
        for id in &members {
            self.send_surface(toplevel, *id);
        }
        if let Some(PageMessage::TextInput { id, .. }) = &self.text_input
            && self.surfaces.root_of(*id) == Some(toplevel)
            && let Some(message) = self.text_input.clone()
        {
            self.page(toplevel, message);
        }
        let focused = self.focused == Some(toplevel);
        self.page(toplevel, PageMessage::Focus { focused });
        if let Some(configured) = configured {
            self.page(toplevel, configured.strip());
        }
        let shape = self.cursor;
        self.page(toplevel, PageMessage::Cursor { shape });
        self.chooser_reattached(toplevel);
        if is_again {
            // The configure first: a frame Linux sends once answered is then a whole one.
            if let Some(configured) = configured {
                self.guest(configure(toplevel, configured));
            }
            for id in members {
                self.stats.released(id);
                for serial in self.frames.release(id) {
                    self.guest(ToGuest::FrameDone { id, serial });
                }
                // A frame Linux sent before the configure reached it may cover only part.
                self.frames.wait_for_whole(id);
            }
        } else {
            for id in members {
                for frame in self.frames.take_held(id) {
                    if self
                        .frames
                        .shown(id, frame.serial, frame.bytes.len(), now)
                        .is_ok()
                    {
                        self.effects.push(Effect::Frame(toplevel, id, frame.bytes));
                    }
                }
            }
        }
        true
    }

    /// The page is going away (it reloads); frames wait for the next one.
    pub(in crate::desktop) fn detach(&mut self, toplevel: WindowId) {
        if let Some(state) = self.toplevels.get_mut(&toplevel) {
            state.is_attached = false;
            state.buttons_down = 0;
        }
        if self.pointer_window == Some(toplevel) {
            self.pointer_window = None;
        }
    }

    /// The page took in a frame of one of its surfaces (and draws it on its next animation
    /// frame); `page` is what it measured, if it did.
    pub(in crate::desktop) fn frame_drawn(
        &mut self,
        toplevel: WindowId,
        (id, serial): (WindowId, u64),
        page: Option<PageTiming>,
        now: Instant,
    ) {
        if self.surfaces.root_of(id) == Some(toplevel) && self.frames.drawn(id, serial, now) {
            self.stats.answered((id, serial), page, now);
            self.guest(ToGuest::FrameDone { id, serial });
        }
    }

    /// Input from a toplevel's page, about its own surfaces only.
    pub(in crate::desktop) fn input(
        &mut self,
        toplevel: WindowId,
        events: Vec<PageInput>,
        now: Instant,
    ) -> Result<(), ApiError> {
        if !self.toplevels.contains_key(&toplevel) {
            return Err(ApiError::not_found("desktop window", toplevel));
        }
        for event in &events {
            if let Some(id) = event.surface()
                && self.surfaces.root_of(id) != Some(toplevel)
            {
                return Err(ApiError::invalid_request(
                    "desktop input names a surface of another window",
                ));
            }
        }
        if events.iter().any(PageInput::shows_on_screen) {
            self.stats.input(toplevel, now);
        }
        for event in events {
            if event.is_deliberate() {
                self.intent.touch(now);
                self.newest_copy.acted();
                if let Some(state) = self.toplevels.get_mut(&toplevel) {
                    state.last_input = Some(now);
                }
            }
            if event.copies(&self.keys_down) {
                self.intent.copied(now);
            }
            self.track(toplevel, &event);
            self.guest(event.into_guest());
        }
        Ok(())
    }

    fn track(&mut self, toplevel: WindowId, event: &PageInput) {
        match event {
            PageInput::PointerMotion { .. } | PageInput::Scroll { .. } => {
                self.pointer_window = Some(toplevel);
            }
            PageInput::PointerLeave { .. } => {
                if self.pointer_window == Some(toplevel) {
                    self.pointer_window = None;
                }
            }
            PageInput::PointerButton { pressed, .. } => {
                if let Some(state) = self.toplevels.get_mut(&toplevel) {
                    state.buttons_down = if *pressed {
                        state.buttons_down.saturating_add(1)
                    } else {
                        state.buttons_down.saturating_sub(1)
                    };
                }
            }
            PageInput::Key {
                code,
                pressed: true,
                ..
            } => {
                if self.keys_down.len() < MAX_KEYS_DOWN {
                    self.keys_down.insert(*code);
                }
            }
            PageInput::Key {
                code,
                pressed: false,
                ..
            } => {
                self.keys_down.remove(code);
            }
            PageInput::Preedit { .. } | PageInput::Commit { .. } => {}
        }
    }

    /// The native window's size and state now; Linux hears of every change.
    pub(in crate::desktop) fn native_state(
        &mut self,
        toplevel: WindowId,
        state: NativeState,
        now: Instant,
    ) {
        let Some(top) = self.toplevels.get_mut(&toplevel) else {
            return;
        };
        if top.configured == Some(state) {
            return;
        }
        let previous = top.configured.map(NativeState::strip);
        top.record_configure(state, now);
        // Full screen, or someone else operating this computer, changes what the page draws.
        if previous.as_ref() != Some(&state.strip()) {
            self.page(toplevel, state.strip());
        }
        self.guest(configure(toplevel, state));
    }

    pub(in crate::desktop) fn focus(&mut self, toplevel: WindowId, is_focused: bool) {
        if !self.toplevels.contains_key(&toplevel) {
            return;
        }
        if is_focused {
            self.last_focused = Some(toplevel);
            if self.focused != Some(toplevel) {
                self.focused = Some(toplevel);
                self.guest(ToGuest::KeyboardFocus { id: Some(toplevel) });
            }
        } else if self.focused == Some(toplevel) {
            self.lose_focus();
        }
        self.page(
            toplevel,
            PageMessage::Focus {
                focused: is_focused,
            },
        );
    }

    /// The person closed the window (its close button, ⌘W, Alt+F4); Linux decides. Asked
    /// again a while later with the window still open, it closes here, whatever Linux does.
    pub(in crate::desktop) fn close_requested(&mut self, toplevel: WindowId, now: Instant) {
        let Some(state) = self
            .toplevels
            .get_mut(&toplevel)
            .filter(|state| !state.is_abandoned)
        else {
            return;
        };
        match state.close_requested_at {
            Some(at) if now.saturating_duration_since(at) >= CLOSE_PATIENCE => {
                self.abandon(toplevel);
                self.is_given_up = self
                    .toplevels
                    .values()
                    .all(|state| state.is_abandoned && state.close_requested_at.is_some());
            }
            Some(_) => {}
            None => {
                state.close_requested_at = Some(now);
                self.guest(ToGuest::CloseRequest { id: toplevel });
            }
        }
    }

    /// Closes the window here while Linux keeps it; its frames are answered from now on, so
    /// Linux never waits on a page that is gone.
    pub(in crate::desktop) fn abandon(&mut self, toplevel: WindowId) {
        let Some(state) = self.toplevels.get_mut(&toplevel) else {
            return;
        };
        if state.is_abandoned {
            return;
        }
        tracing::info!(window = toplevel, "closed a desktop window Linux kept open");
        state.is_abandoned = true;
        state.is_attached = false;
        state.throttle = super::Throttle::default();
        let now = Instant::now();
        for id in self.surfaces.subtree(toplevel) {
            self.stats.closed(id, now);
            for serial in self.frames.release(id) {
                self.guest(ToGuest::FrameDone { id, serial });
            }
        }
        if self.pointer_window == Some(toplevel) {
            self.pointer_window = None;
        }
        if self.focused == Some(toplevel) {
            self.lose_focus();
        }
        self.chooser_window_gone(toplevel);
        self.native(toplevel, Native::Destroy);
    }

    /// The person asked for the app while all that is left of it was closed here alone: those
    /// windows open again, the one last used in front, and Linux draws them anew. False without
    /// any, when Linux is to show one.
    pub(in crate::desktop) fn bring_back(&mut self, now: Instant) -> bool {
        let is_abandoned = |state: &Toplevel| state.is_abandoned;
        if self.toplevels.is_empty() || !self.toplevels.values().all(is_abandoned) {
            return false;
        }
        self.is_given_up = false;
        let mut toplevels: Vec<WindowId> = self.toplevels.keys().copied().collect();
        toplevels.sort_by_key(|id| self.last_focused == Some(*id));
        for toplevel in toplevels {
            if let Some(state) = self.toplevels.get_mut(&toplevel) {
                *state = state.anew();
            }
            self.create(toplevel, true, now);
        }
        true
    }

    pub(in crate::desktop) fn minimize(&mut self, toplevel: WindowId) {
        if self.toplevels.contains_key(&toplevel) {
            self.native(toplevel, Native::Act(WindowAction::Minimize));
        }
    }

    /// The person closed every window there was, and Linux kept them: the app is to quit.
    pub(in crate::desktop) fn is_given_up(&self) -> bool {
        self.is_given_up
    }

    /// Asked to open again with no window: Linux shows Claude Desktop's window again.
    pub(in crate::desktop) fn activate(&mut self) {
        self.guest(ToGuest::Activate);
    }
}

fn configure(id: WindowId, state: NativeState) -> ToGuest {
    ToGuest::Configure {
        id,
        width: state.width,
        height: state.height,
        activated: state.activated,
        maximized: state.maximized,
        fullscreen: state.fullscreen,
    }
}
