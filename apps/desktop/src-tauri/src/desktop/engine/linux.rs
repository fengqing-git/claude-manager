//! What Linux sends, message by message.

use std::time::Duration;

use cm_desktop_wire::{MAX_BUFFER_SIDE, Role, ToHost, VERSION, WindowAction, WindowId};
use tokio::time::Instant;

use super::effects::{Chooser, Listing, Size};
use super::{DEFAULT_SIZE, Effect, Engine, Native, PageMessage, Toplevel};
use crate::desktop::sound::Piece;
use crate::desktop::surfaces::{Change, Geometry, MAX_OFFSET};
use crate::desktop::violation::Violation;

/// How long after the person's input in a window Linux may maximize, minimize or take it
/// full screen (or back): the app acting on a click or a key, not on its own.
const ACTION_WINDOW: Duration = Duration::from_secs(5);

impl Engine {
    pub(super) fn receive(
        &mut self,
        message: ToHost,
        payload: &[u8],
        now: Instant,
    ) -> Result<(), Violation> {
        if !self.has_hello {
            let ToHost::Hello { version, sound, .. } = message else {
                return Err(Violation::Rule("a message before hello"));
            };
            if version != VERSION {
                return Err(Violation::Version(version));
            }
            self.has_hello = true;
            self.linux_has_sound = sound;
            return Ok(());
        }
        match message {
            ToHost::Hello { .. } => return Err(Violation::Rule("a second hello")),
            ToHost::Window {
                id,
                role,
                parent,
                x,
                y,
                width,
                height,
            } => self.window(
                id,
                role,
                parent,
                Geometry {
                    x,
                    y,
                    width,
                    height,
                },
                now,
            )?,
            ToHost::Title { id, title } => {
                if let Some(state) = self.toplevels.get_mut(&id) {
                    state.throttle.title(clean_title(&title));
                }
            }
            ToHost::Limits {
                id,
                min_width,
                min_height,
                max_width,
                max_height,
            } => {
                if let Some(state) = self.toplevels.get_mut(&id) {
                    let (min, max) = limits(min_width, min_height, max_width, max_height);
                    state.throttle.limits(min, max);
                }
            }
            ToHost::Request { id, action } => self.request(id, action, now),
            ToHost::Closed { id } => self.closed(id),
            ToHost::Frame {
                id,
                serial,
                scale,
                scale_120,
                width,
                height,
                rects,
            } => self.frame(
                id,
                serial,
                (scale, scale_120, width, height),
                &rects,
                payload,
                now,
            )?,
            ToHost::Cursor { shape } => {
                self.cursor = shape;
                let target = self.pointer_window.or(self.focused);
                if let Some(state) = target.and_then(|id| self.toplevels.get_mut(&id)) {
                    state.throttle.cursor(shape);
                }
            }
            ToHost::Sound { position } => {
                if self.has_sound() {
                    self.effects
                        .push(Effect::Sound(Piece::new(position, payload)));
                }
            }
            ToHost::TextInput {
                id,
                active,
                x,
                y,
                width,
                height,
            } => {
                if x.abs() > MAX_OFFSET
                    || y.abs() > MAX_OFFSET
                    || width > MAX_BUFFER_SIDE
                    || height > MAX_BUFFER_SIDE
                {
                    return Err(Violation::Rule("a caret far outside its window"));
                }
                if let Some(root) = self.surfaces.root_of(id) {
                    let message = PageMessage::TextInput {
                        id,
                        active,
                        x,
                        y,
                        width,
                        height,
                    };
                    self.text_input = Some(message.clone());
                    if let Some(state) = self.toplevels.get_mut(&root) {
                        state.throttle.text_input(message);
                    }
                }
            }
            ToHost::Clipboard { text } => {
                if self.intent.allows_copy(now, self.focused.is_some()) {
                    self.newest_copy.made_in_linux();
                    self.effects.push(Effect::Clipboard(text));
                } else {
                    self.newest_copy.forget();
                    tracing::debug!(
                        bytes = text.len(),
                        "ignored a copy the person did not just make"
                    );
                }
            }
            ToHost::ClipboardImage { .. } => {
                if self.intent.allows_copy(now, self.focused.is_some()) {
                    self.newest_copy.made_in_linux();
                    self.effects.push(Effect::ClipboardImage(payload.to_vec()));
                } else {
                    self.newest_copy.forget();
                    tracing::debug!(
                        bytes = payload.len(),
                        "ignored an image the person did not just copy"
                    );
                }
            }
            ToHost::AppIcon { .. } => {
                if self.has_icon {
                    tracing::debug!("ignored another icon of Claude Desktop");
                } else {
                    self.has_icon = true;
                    self.effects.push(Effect::AppIcon(payload.to_vec()));
                }
            }
            ToHost::OpenUrl { url } => self.open_url(&url, now),
            ToHost::OpenPath { path, reveal } => {
                if self.intent.allows_open(now, self.focused.is_some()) {
                    self.effects.push(Effect::OpenPath { path, reveal });
                } else {
                    tracing::debug!(reveal, "ignored a file the person did not just open");
                }
            }
            ToHost::ChooseFolders {
                request,
                title,
                accept_label,
                multiple,
                current_folder,
                home,
            } => self.choose_folders(
                Chooser {
                    request,
                    title: clean_title(&title),
                    accept_label: accept_label.map(|label| clean_title(&label)),
                    multiple,
                    current_folder,
                    home,
                },
                now,
            ),
            ToHost::ChooseClosed { request } => self.choose_closed(request),
            ToHost::Folders {
                listing,
                path,
                entries,
                truncated,
                error,
            } => self.folders(
                listing,
                Listing {
                    path,
                    entries,
                    truncated,
                    error,
                },
            ),
            ToHost::Exited { code } => {
                tracing::info!(?code, app = %self.app, "the desktop app is over in Linux");
                self.effects.push(Effect::Leaving);
            }
        }
        Ok(())
    }

    fn window(
        &mut self,
        id: WindowId,
        role: Role,
        parent: Option<WindowId>,
        geometry: Geometry,
        now: Instant,
    ) -> Result<(), Violation> {
        if self.surfaces.is_new(id) {
            if !self.new_surfaces.take(now) {
                return Err(Violation::Rule("windows opening too fast"));
            }
            if role == Role::Toplevel && !self.new_toplevels.take(now) {
                return Err(Violation::Rule("toplevel windows opening too fast"));
            }
        }
        match self.surfaces.update(id, role, parent, geometry)? {
            Change::NewToplevel => {
                self.toplevels.insert(id, Toplevel::default());
                let (width, height) = if geometry.width == 0 || geometry.height == 0 {
                    DEFAULT_SIZE
                } else {
                    (geometry.width, geometry.height)
                };
                let focus = self.intent.allows_focus(now, self.focused.is_some());
                let awaited = std::mem::take(&mut self.is_awaited);
                self.reopening.shown();
                self.native(
                    id,
                    Native::Create {
                        width,
                        height,
                        focus,
                        awaited,
                    },
                );
                if !self.has_run {
                    self.has_run = true;
                    self.effects.push(Effect::Running);
                    self.send_waiting_conversation(now);
                }
            }
            Change::Toplevel => {
                self.resized_by_linux(id, geometry.width, geometry.height, now);
                if let Some(state) = self.toplevels.get_mut(&id) {
                    state.throttle.surface(id);
                }
            }
            // Openings are paced above; the page needs a new popup before its first frame.
            Change::NewPopup => {
                let root = self.surfaces.root_of(id).unwrap_or(id);
                self.send_surface(root, id);
            }
            Change::Popup => {
                let root = self.surfaces.root_of(id).unwrap_or(id);
                let members = self.surfaces.subtree(id);
                if let Some(state) = self.toplevels.get_mut(&root) {
                    for member in members {
                        state.throttle.surface(member);
                    }
                }
            }
        }
        Ok(())
    }

    /// A size Linux chose for a toplevel: the window follows, unless it is a size this
    /// computer configured lately and Linux is only catching up with the person's resize.
    fn resized_by_linux(&mut self, id: WindowId, width: u32, height: u32, now: Instant) {
        let Some(toplevel) = self.toplevels.get_mut(&id) else {
            return;
        };
        if width == 0 || height == 0 || toplevel.is_catching_up(width, height, now) {
            return;
        }
        toplevel.throttle.size((width, height));
    }

    /// What Linux asks of a toplevel's frame. Dragging needs a press in the window; changing
    /// its state needs the person's input there just before; coming forward with the focus
    /// needs them to be using the session, and is otherwise only a request for attention.
    fn request(&mut self, id: WindowId, action: WindowAction, now: Instant) {
        let is_focused = self.focused.is_some();
        let allows_focus = self.intent.allows_focus(now, is_focused);
        let Some(toplevel) = self.toplevels.get_mut(&id) else {
            return;
        };
        let change = match action {
            WindowAction::Move | WindowAction::Resize { .. } => {
                if toplevel.buttons_down == 0 {
                    tracing::debug!(window = id, "ignored a drag without a press");
                    return;
                }
                // The native drag takes the release, which the page then never sees.
                toplevel.buttons_down = 0;
                Native::Act(action)
            }
            WindowAction::Activate => {
                if allows_focus {
                    Native::Act(action)
                } else {
                    Native::Attention
                }
            }
            WindowAction::Minimize
            | WindowAction::Maximize
            | WindowAction::Unmaximize
            | WindowAction::Fullscreen
            | WindowAction::Unfullscreen => {
                let is_asked = toplevel
                    .last_input
                    .is_some_and(|at| now.saturating_duration_since(at) <= ACTION_WINDOW);
                if !is_asked {
                    tracing::debug!(
                        window = id,
                        ?action,
                        "ignored a window change nobody asked for"
                    );
                    return;
                }
                Native::Act(action)
            }
        };
        if !toplevel.throttle.spend_native(now) {
            tracing::debug!(
                window = id,
                ?action,
                "ignored a window change over the budget"
            );
            return;
        }
        self.native(id, change);
    }

    fn closed(&mut self, id: WindowId) {
        let Some(surface) = self.surfaces.get(id) else {
            return;
        };
        let (root, is_toplevel) = (surface.root, surface.role == Role::Toplevel);
        let removed = self.surfaces.remove(id);
        if let Some(state) = self.toplevels.get_mut(&root) {
            for gone in &removed {
                state.throttle.forget(*gone);
            }
        }
        let now = Instant::now();
        for gone in &removed {
            self.stats.closed(*gone, now);
            self.frames.release(*gone);
            if matches!(&self.text_input, Some(PageMessage::TextInput { id, .. }) if id == gone) {
                self.text_input = None;
            }
        }
        if is_toplevel {
            self.toplevels.remove(&root);
            if self.toplevels.is_empty() {
                self.newest_copy.forget();
            }
            if self.pointer_window == Some(root) {
                self.pointer_window = None;
            }
            if self.focused == Some(root) {
                self.lose_focus();
            }
            self.chooser_window_gone(root);
            self.native(root, Native::Destroy);
            if self.toplevels.is_empty() {
                self.last_window_went(now);
            }
        } else {
            self.flush_surfaces(root);
            for gone in removed.into_iter().rev() {
                self.page(root, PageMessage::Closed { id: gone });
            }
        }
    }

    fn open_url(&mut self, url: &str, now: Instant) {
        let Ok(parsed) = url::Url::parse(url) else {
            tracing::debug!("ignored a link that is not a URL");
            return;
        };
        if !matches!(parsed.scheme(), "http" | "https") || parsed.host().is_none() {
            tracing::debug!(
                scheme = parsed.scheme(),
                "ignored a link that is not http(s)"
            );
            return;
        }
        if !self.intent.allows_link(now, self.focused.is_some()) {
            tracing::debug!("ignored a link the person did not just open");
            return;
        }
        self.effects.push(Effect::OpenUrl(parsed.into()));
    }
}

/// What the native title bar, Mission Control and the taskbar show: no control characters.
fn clean_title(title: &str) -> String {
    title
        .chars()
        .map(|character| {
            if character.is_control() {
                ' '
            } else {
                character
            }
        })
        .collect::<String>()
        .trim()
        .to_owned()
}

/// Limits in logical pixels, 0 for none; a maximum below the minimum is dropped.
fn limits(
    min_width: u32,
    min_height: u32,
    max_width: u32,
    max_height: u32,
) -> (Option<Size>, Option<Size>) {
    let side = |value: u32| value.min(MAX_BUFFER_SIDE);
    let min = (min_width > 0 || min_height > 0).then(|| (side(min_width), side(min_height)));
    let max = (max_width > 0 || max_height > 0).then(|| {
        let unbounded = |value: u32| {
            if value == 0 {
                MAX_BUFFER_SIDE
            } else {
                side(value)
            }
        };
        (unbounded(max_width), unbounded(max_height))
    });
    let max = max.filter(|(width, height)| {
        min.is_none_or(|(min_width, min_height)| *width >= min_width && *height >= min_height)
    });
    (min, max)
}
