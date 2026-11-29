//! Claude Desktop's icon from Linux, for the account's Dock or taskbar icon.

use super::Session;
use crate::desktop::native::BeforeShowing;

impl Session {
    pub(super) fn app_icon(&mut self, png: Vec<u8>) {
        crate::desktop::icon_store::received(&self.app, self.instance, png);
    }

    /// Windows: a new window joins the account's taskbar group, with its icon, before it shows.
    pub(super) fn before_showing(&self) -> BeforeShowing {
        #[cfg(windows)]
        {
            let (app, instance) = (self.app.clone(), self.instance);
            Box::new(move |window| {
                crate::desktop::icon_store::dress_window_now(&app, instance, window);
            })
        }
        #[cfg(not(windows))]
        Box::new(|_| {})
    }
}
