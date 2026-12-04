//! The app's own icon from Linux, for the account's Dock or taskbar icon.

use super::Session;
use crate::desktop::native::BeforeShowing;

impl Session {
    pub(super) fn app_icon(&mut self, png: Vec<u8>) {
        crate::desktop::icon_store::received(&self.app, self.key(), png);
    }

    /// Windows: a new window joins the taskbar group of its app for the account, with its icon,
    /// before it shows.
    pub(super) fn before_showing(&self) -> BeforeShowing {
        #[cfg(windows)]
        {
            let (app, key) = (self.app.clone(), self.key());
            Box::new(move |window| {
                crate::desktop::icon_store::dress_window_now(&app, key, window);
            })
        }
        #[cfg(not(windows))]
        Box::new(|_| {})
    }
}
