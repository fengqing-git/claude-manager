//! The app's main window (the first toplevel of each of its Wayland connections) opens at the
//! size it last had, kept in a file per app under `~/.cache/cm-desktop` (see `window_size`).

use std::collections::HashSet;
use std::path::PathBuf;

use wayland_server::Client;
use wayland_server::backend::ClientId;

use crate::linux::state::State;
use crate::linux::window::WindowKey;
use crate::window_size;

#[derive(Default)]
pub(crate) struct MainWindows {
    keys: HashSet<WindowKey>,
    clients: HashSet<ClientId>,
    remembered: Option<Option<(i32, i32)>>,
}

fn file(name: &str) -> Option<PathBuf> {
    std::env::var_os("HOME").map(|home| PathBuf::from(home).join(".cache/cm-desktop").join(name))
}

impl State {
    /// A new toplevel: the first one of an app connection is its main window.
    pub fn note_toplevel(&mut self, key: WindowKey, client: &Client) {
        if self.main_windows.clients.contains(&client.id()) || !self.is_app_client(client) {
            return;
        }
        self.main_windows.clients.insert(client.id());
        self.main_windows.keys.insert(key);
    }

    /// The size a main window opens at, if one was kept.
    pub fn remembered_size(&mut self, key: WindowKey) -> Option<(i32, i32)> {
        if !self.main_windows.keys.contains(&key) {
            return None;
        }
        let name = self.app.kind.spec().window_size_name;
        let remembered = *self.main_windows.remembered.get_or_insert_with(|| {
            let text = std::fs::read_to_string(file(name)?).ok()?;
            window_size::parse(&text)
        });
        let screen = (self.output.width as i32, self.output.height as i32);
        remembered.map(|size| window_size::fit(size, screen))
    }

    /// Keeps a main window's size before it goes away (or the session ends).
    pub fn remember_size(&mut self, key: WindowKey) {
        if !self.main_windows.keys.contains(&key) {
            return;
        }
        let Some(size) = self
            .windows
            .get(key)
            .and_then(|window| window.announced)
            .map(|announced| (announced.rect.width, announced.rect.height))
        else {
            return;
        };
        if window_size::parse(&window_size::format(size)).is_none() {
            return;
        }
        self.main_windows.remembered = Some(Some(size));
        if let Some(path) = file(self.app.kind.spec().window_size_name) {
            let _ = std::fs::write(path, window_size::format(size));
        }
    }

    pub fn remember_main_windows(&mut self) {
        let keys: Vec<WindowKey> = self.main_windows.keys.iter().copied().collect();
        for key in keys {
            self.remember_size(key);
        }
    }

    pub fn forget_main_window(&mut self, key: WindowKey) {
        self.main_windows.keys.remove(&key);
    }

    /// A connection of the app itself (not a portal's or the keyring's dialogs).
    fn is_app_client(&self, client: &Client) -> bool {
        let Some(program) = &self.app.program else {
            return false;
        };
        client
            .get_credentials(&self.handle)
            .is_ok_and(|credentials| {
                std::fs::read_link(format!("/proc/{}/exe", credentials.pid))
                    .is_ok_and(|exe| exe == *program)
            })
    }
}
