//! Pages and raising for a session of Google Chrome (see `chrome_pages`), and what
//! `activate` means for either app.

use std::time::{Duration, Instant};

use calloop::timer::{TimeoutAction, Timer};
use cm_desktop_wire::WindowAction;
use wayland_server::Resource;

use crate::app_spec::AppKind;
use crate::chrome_pages::Show;
use crate::linux::open_url;
use crate::linux::state::State;
use crate::linux::window::WindowKey;

const START_CHECK_EVERY: Duration = Duration::from_millis(250);

impl State {
    /// This computer asks for the app's window. Claude Desktop is launched again, which shows
    /// it. For Google Chrome that would add a window, so one that is there is raised.
    pub fn activate_app(&mut self) {
        // Nothing is started in a session that is stopping its app.
        if self.ending.is_some() {
            return;
        }
        self.closing.window_asked(Instant::now());
        if self.app.kind == AppKind::Claude {
            self.app.relaunch();
            return;
        }
        let shown = self.shown_toplevel();
        match self.app.pages.show(shown.is_some()) {
            Show::Raise => {
                if let Some(key) = shown {
                    self.request(key, WindowAction::Activate);
                }
            }
            Show::Launch => self.run_chrome(Vec::new()),
            Show::Wait => {}
        }
    }

    /// A `claude://` link for Claude Desktop, which shows its window for it.
    pub fn open_uri(&mut self, url: &str) {
        if self.ending.is_none() {
            self.closing.window_asked(Instant::now());
            self.app.open_uri(url);
        }
    }

    /// A web page for Google Chrome, or a file, which must be in a shared folder; Claude Desktop
    /// takes none. The link is never logged.
    pub fn open_page(&mut self, url: String) {
        if self.app.kind != AppKind::Chrome {
            return;
        }
        let url = if cm_desktop_wire::is_web_link(&url) {
            url
        } else {
            match open_url::shared_page(&url) {
                Ok(url) => url,
                Err(rejection) => {
                    eprintln!("cm-desktop-display: refused a page: {}", rejection.reason());
                    return;
                }
            }
        };
        self.closing.window_asked(Instant::now());
        if let Some(url) = self.app.pages.offer(url) {
            self.run_chrome(vec![url]);
        }
    }

    /// Launches Google Chrome: beside the running one, or as the app anew when it quit.
    fn run_chrome(&mut self, urls: Vec<String>) {
        // Nothing is started in a session that is stopping its app.
        if self.ending.is_some() {
            return;
        }
        // An exit not collected yet would pass for a running app.
        self.reap();
        if self.app.is_running() {
            self.app.hand_over(&urls);
            return;
        }
        match self.app.start(urls) {
            Ok(()) => {
                self.presence.starting_again();
                self.watch_chrome_start();
            }
            Err(error) => {
                eprintln!("cm-desktop-display: could not start the app again: {error}");
            }
        }
    }

    /// Opens the pages that arrived while Google Chrome started, once it shows a window.
    pub fn watch_chrome_start(&mut self) {
        let armed = self.loop_handle.insert_source(
            Timer::from_duration(START_CHECK_EVERY),
            |_, _, state: &mut State| {
                let has_window = state.shown_toplevel().is_some();
                match state.app.pages.settle(has_window, Instant::now()) {
                    None => TimeoutAction::ToDuration(START_CHECK_EVERY),
                    Some(held) => {
                        if !held.is_empty() && state.ending.is_none() {
                            state.app.hand_over(&held);
                        }
                        TimeoutAction::Drop
                    }
                }
            },
        );
        if armed.is_err() {
            eprintln!("cm-desktop-display: cannot watch the app start");
        }
    }

    /// The toplevel this computer shows that has the keyboard, else the newest one.
    fn shown_toplevel(&self) -> Option<WindowKey> {
        let is_shown = |key: &WindowKey| {
            self.windows
                .get(*key)
                .is_some_and(|window| window.wire.is_some() && window.toplevel().is_some())
        };
        self.seat
            .keyboard_focus
            .as_ref()
            .and_then(|surface| self.window_of_surface(&surface.id()))
            .map(|key| self.windows.root(key))
            .filter(is_shown)
            .or_else(|| {
                self.windows
                    .all
                    .iter()
                    .filter(|(key, _)| is_shown(key))
                    .max_by_key(|(_, window)| window.wire)
                    .map(|(key, _)| *key)
            })
    }
}
