//! The app's own icon from Linux, for the account's Dock or taskbar icon.

use super::Session;
use crate::desktop::native::BeforeShowing;

impl Session {
    pub(super) fn app_icon(&mut self, png: Vec<u8>) {
        crate::desktop::icon_store::received(&self.app, self.key(), png);
    }

    /// Windows: a new window joins the account's taskbar group, with its icon, before it shows.
    pub(super) fn before_showing(&self) -> BeforeShowing {
        // Only Claude Desktop's windows group as Claude; Google Chrome is macOS only.
        #[cfg(windows)]
        if self.kind.is_claude() {
            let (app, instance) = (self.app.clone(), self.instance);
            return Box::new(move |window| {
                crate::desktop::icon_store::dress_window_now(&app, instance, window);
            });
        }
        Box::new(|_| {})
    }
}
