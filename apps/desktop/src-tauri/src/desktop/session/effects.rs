//! Carrying out what the engine decided: messages to Linux, the native windows, the pages,
//! the clipboard, the account's browser, and files opened on this computer.

use std::path::Path;

use cm_desktop_wire::{WindowAction, WindowId, encode};
use cm_model::InstanceId;
use cm_proto::method::{BrowserOpen, BrowserOpenFile, Method as _};
use cm_proto::{OpenBrowser, OpenBrowserFile};
use tauri::{AppHandle, Theme};
use tauri_plugin_opener::OpenerExt as _;
use tokio::time::Instant;

use super::copies::Copied;
use super::ending::stalled;
use super::{End, Session, Shown};
use crate::desktop::elsewhere;
use crate::desktop::engine::{Effect, Native, PageMessage};
use crate::desktop::files::Shares;
use crate::desktop::gate::{Arriving, Entrance, can_bring_forward};
use crate::desktop::host_clipboard;
use crate::desktop::native::{self, Made};
use crate::desktop::open_path::{self, Opening};
use crate::desktop::status::{DesktopStatus, Phase};
use crate::link::DaemonLink;
use crate::linked_window::trust;
use crate::streams::{send_bytes, send_json};

impl Session {
    /// Carries out the effects, those that follow from them included, and hands Linux what
    /// they said in one write; ends the session once Linux stopped reading, or said that the
    /// app is over.
    pub(super) fn flush(&mut self) -> Option<End> {
        let mut outgoing = Vec::new();
        let mut is_leaving = false;
        loop {
            let effects = self.engine.take_effects();
            if effects.is_empty() {
                break;
            }
            for effect in effects {
                is_leaving |= effect == Effect::Leaving;
                self.apply(effect, &mut outgoing);
            }
        }
        if !outgoing.is_empty()
            && let Some(outbox) = &self.outbox
            && outbox.send(outgoing).is_err()
        {
            tracing::warn!(instance = %self.instance, app = %self.kind, "the desktop display stopped reading");
            return Some(stalled());
        }
        is_leaving.then_some(End::Leaving)
    }

    fn apply(&mut self, effect: Effect, outgoing: &mut Vec<u8>) {
        match effect {
            Effect::Guest(message) => {
                let encoded = message.validate().and_then(|()| encode(&message, &[]));
                match encoded {
                    Ok(bytes) => outgoing.extend_from_slice(&bytes),
                    Err(error) => tracing::warn!(%error, "left out a message to Linux"),
                }
            }
            Effect::Encoded(bytes) => outgoing.extend_from_slice(&bytes),
            Effect::Native(toplevel, native) => self.native(toplevel, native),
            Effect::Page(toplevel, message) => {
                if matches!(message, PageMessage::PickerClosed { .. }) {
                    self.picker_closed();
                }
                if let Some(channel) = self.channels.get(&toplevel) {
                    send_json(channel, &message);
                    self.caret.sent(toplevel, &message, Instant::now());
                }
            }
            Effect::Frame(toplevel, id, bytes) => {
                if let Some(channel) = self.channels.get(&toplevel) {
                    send_bytes(channel, bytes);
                    self.engine.frame_handed(id, Instant::now());
                }
            }
            Effect::Sound(piece) => self.play(piece),
            Effect::Clipboard(text) => self.copy(Copied::Text(text)),
            Effect::ClipboardImage(png) => self.copy(Copied::Png(png)),
            Effect::AppIcon(png) => self.app_icon(png),
            Effect::OpenUrl(url) => self.open_link(url),
            Effect::OpenPath { path, reveal } => self.open_path(path, reveal),
            Effect::Running => self.report(DesktopStatus::new(self.key(), Phase::Running)),
            // The session's end (`flush`).
            Effect::Leaving => {}
            Effect::Raise => self.raise_main(),
            Effect::Pick(toplevel, chooser) => self.show_picker(toplevel, chooser),
            Effect::Folders(listing, folders) => self.folders_listed(listing, folders),
        }
    }

    fn copy(&mut self, copied: Copied) {
        self.engine.clipboard_is_at(host_clipboard::change());
        self.copies.copy(copied);
    }

    fn native(&mut self, toplevel: WindowId, native: Native) {
        if let Native::Create {
            width,
            height,
            focus,
            awaited,
        } = native
        {
            self.create_window(toplevel, (width, height), focus, awaited);
            return;
        }
        let Some(window) = self.window(toplevel).cloned() else {
            return;
        };
        match native {
            Native::Create { .. } => {}
            // Nobody here asked for it: a linked window leaves this computer's Dock alone.
            Native::Attention if trust::is_guarded() => {}
            Native::Act(action) if can_bring_forward(action) && !self.may_come_forward() => {}
            Native::Attention => native::ask_for_attention(&window),
            // Maximized, full screen or minimized, the window keeps the size it has.
            Native::Resize { width, height } => {
                if native::is_normal(&window) {
                    native::resize(&window, width, height, self.has_bar());
                }
                self.read_state(toplevel);
            }
            Native::Title(title) => {
                native::set_title(&window, &trust::mark_title(&self.app, &title));
            }
            Native::Limits { min, max } => {
                if let Some(shown) = self.windows.get_mut(&toplevel) {
                    shown.limits = (min, max);
                    // Linux may have dropped the limits it had, which has to be set too.
                    shown.are_limits_held = true;
                }
                self.apply_limits(toplevel);
            }
            // A drag runs the main thread's own loop until it ends; its events tell the rest.
            Native::Act(action @ (WindowAction::Move | WindowAction::Resize { .. })) => {
                native::act(&window, action);
            }
            Native::Act(action) => {
                if action == WindowAction::Activate {
                    self.want_focus();
                }
                native::act(&window, action);
                self.read_state(toplevel);
            }
            Native::Destroy => {
                if let Some(shown) = self.windows.remove(&toplevel) {
                    self.channels.remove(&toplevel);
                    self.sessions().remove_route(shown.window.label());
                    native::destroy(&shown.window);
                }
                self.sound_detached(toplevel);
                self.cancel_uploads(Some(toplevel));
            }
        }
    }

    fn create_window(&mut self, toplevel: WindowId, size: (u32, u32), focus: bool, awaited: bool) {
        let Some(label) = self.sessions().add_route(self.key(), self.number, toplevel) else {
            return;
        };
        let generation = self.next_generation;
        self.next_generation += 1;
        let arriving = Arriving {
            focus,
            awaited,
            is_guarded: trust::is_guarded(),
        };
        let entrance = arriving.entrance(|| self.app_is_in_front());
        if entrance == Entrance::Forward {
            self.want_focus();
        }
        let near = self
            .engine
            .focused()
            .or(self.last_focused)
            .and_then(|id| self.window(id));
        let created = native::create(
            &self.app,
            self.kind,
            &label,
            (toplevel, generation),
            size,
            near,
            entrance,
            self.has_bar(),
            self.events.clone(),
            self.before_showing(),
        );
        match created {
            Ok(Made { window, is_focused }) => {
                // A switch while no window was open reached nobody; the new window knows.
                let theme = window.theme().unwrap_or_else(|_| native::system_theme());
                self.engine.appearance(theme == Theme::Dark);
                self.windows.insert(
                    toplevel,
                    Shown {
                        window,
                        generation,
                        limits: (None, None),
                        are_limits_held: false,
                    },
                );
                // A focus it took as it was made, which no event told: Linux hears it before
                // the window's first configure.
                if is_focused {
                    self.engine.focus(toplevel, true);
                    self.last_focused = Some(toplevel);
                }
                self.read_state(toplevel);
                self.schedule_output_check();
            }
            Err(error) => {
                tracing::warn!(%error, "could not open a desktop window");
                self.sessions().remove_route(&label);
                // Linux keeps a window nobody can see; nothing of it reaches this computer.
                self.engine.abandon(toplevel);
            }
        }
    }

    /// A file Claude Desktop opened or showed, on this computer if it is in a shared folder; a
    /// web page in the account's own browser, never this computer's.
    fn open_path(&self, path: String, reveal: bool) {
        let app = self.app.clone();
        let link = self.link.clone();
        let instance = self.instance;
        tokio::spawn(async move {
            let shares = Shares::of(&link, instance).await;
            let decided =
                tokio::task::spawn_blocking(move || open_path::decide(&path, reveal, &shares))
                    .await;
            let mut opening = match decided {
                Ok(Ok(opening)) => opening,
                Ok(Err(reason)) => {
                    tracing::info!(reveal, reason, "did not open a file from Claude Desktop");
                    return;
                }
                Err(_) => return,
            };
            if let Opening::Browse(path) = &opening
                && !browse(&app, &link, instance, path).await
            {
                opening = Opening::Reveal(path.clone());
            }
            let kind = opening.kind();
            let done = match opening {
                Opening::Open(path) => app.opener().open_path(path.to_string_lossy(), None::<&str>),
                Opening::Browse(_) => Ok(()),
                Opening::Reveal(path) => app.opener().reveal_item_in_dir(path),
            };
            match done {
                Ok(()) => tracing::info!(
                    kind,
                    asked_to_reveal = reveal,
                    "opened a file from Claude Desktop"
                ),
                // The error can quote the command and its path.
                Err(_) => tracing::info!(kind, "could not open a file from Claude Desktop"),
            }
        });
    }

    /// A link Claude Desktop opened, in the account's own browser: never this computer's.
    fn open_link(&self, url: String) {
        // The person clicked in this app: let their account's Chrome come forward for it.
        #[cfg(target_os = "macos")]
        {
            let _ = self
                .app
                .run_on_main_thread(crate::desktop::helper::yield_to_chrome);
        }
        let (app, link) = (self.app.clone(), self.link.clone());
        let params = serde_json::json!(OpenBrowser {
            instance: self.instance,
            url: Some(url),
        });
        tauri::async_runtime::spawn(async move {
            // Claude Manager may open the account's Chrome here for it first (`pages`).
            let opened = crate::desktop::pages::open(&app, &link, BrowserOpen::NAME, params);
            if let Err(error) = opened.await {
                tracing::info!(code = %error.code, "could not open Claude Desktop's link");
            }
        });
    }
}

/// Shows a file in the account's own Google Chrome, which the daemon and Linux check again.
/// False when it cannot; while the person is asked about Google Chrome open in another app, the
/// file waits for their answer.
async fn browse(app: &AppHandle, link: &DaemonLink, instance: InstanceId, file: &Path) -> bool {
    // The person clicked in this app, as for a link.
    #[cfg(target_os = "macos")]
    {
        let _ = app.run_on_main_thread(crate::desktop::helper::yield_to_chrome);
    }
    let params = serde_json::json!(OpenBrowserFile {
        instance,
        path: file.to_string_lossy().into_owned(),
    });
    match crate::desktop::pages::open(app, link, BrowserOpenFile::NAME, params).await {
        Ok(_) => true,
        Err(error) => {
            tracing::info!(code = %error.code, "could not open Claude Desktop's file in Google Chrome");
            elsewhere::is_marked(&error)
        }
    }
}
