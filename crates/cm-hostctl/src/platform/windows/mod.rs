//! Windows desktop: GDI screenshots, Win32 windows, UI Automation, SendInput, a tray guard.
//!
//! Coordinates are physical pixels of the virtual screen: the process opts into
//! per-monitor DPI awareness (v2) before it touches a window, so Win32 reports unscaled
//! values and every display has a scale of 1.

mod access;
mod apps;
mod automation;
mod capture;
mod clipboard;
mod com;
mod command_line;
mod displays;
mod dpi;
mod error;
mod foreground;
mod geometry;
mod guard;
mod input;
mod launch;
mod priority;
mod process;
#[cfg(test)]
mod smoke_tests;
mod system;
mod wide;
mod window_list;

pub(crate) use guard::run_guard;
pub(crate) use priority::lower_priority;

use super::{
    AppInfo, AppTarget, CaptureTarget, Desktop, Display, ElementRef, Frame, KeyCombo,
    LaunchRequest, Permissions, PlatformError, Point, PointerAction, SystemInfo, TreeLimits,
    UiAction, UiNode, UiQuery, UiTarget, WindowInfo,
};

pub(crate) struct WindowsDesktop {
    automation: automation::Automation,
    /// Declared last so it is dropped last, after every COM object above.
    _apartment: com::Apartment,
}

impl WindowsDesktop {
    pub(crate) fn new() -> Self {
        dpi::become_dpi_aware();
        let apartment = com::Apartment::join();
        Self {
            automation: automation::Automation::new(),
            _apartment: apartment,
        }
    }
}

impl Desktop for WindowsDesktop {
    fn system(&mut self) -> SystemInfo {
        system::system()
    }

    /// Windows asks for no screen recording or accessibility permission.
    fn permissions(&mut self) -> Permissions {
        Permissions::default()
    }

    fn ensure_screen(&mut self) -> Result<(), PlatformError> {
        access::ensure_input_desktop()
    }

    fn displays(&mut self) -> Result<Vec<Display>, PlatformError> {
        displays::displays()
    }

    fn windows(&mut self) -> Result<Vec<WindowInfo>, PlatformError> {
        window_list::window_infos()
    }

    fn apps(&mut self) -> Result<Vec<AppInfo>, PlatformError> {
        apps::apps()
    }

    fn capture(&mut self, target: &CaptureTarget) -> Result<Frame, PlatformError> {
        capture::capture(target)
    }

    fn cursor(&mut self) -> Result<Point, PlatformError> {
        input::cursor()
    }

    fn owner_at(&mut self, point: Point) -> Result<Option<u32>, PlatformError> {
        Ok(access::owner_at(point))
    }

    fn ui_tree(
        &mut self,
        target: &UiTarget,
        limits: TreeLimits,
    ) -> Result<Vec<UiNode>, PlatformError> {
        self.automation.tree(target, limits)
    }

    fn ui_find(
        &mut self,
        target: &UiTarget,
        query: &UiQuery,
        limit: usize,
    ) -> Result<Vec<UiNode>, PlatformError> {
        self.automation.find(target, query, limit)
    }

    fn ui_act(&mut self, element: ElementRef, action: &UiAction) -> Result<(), PlatformError> {
        self.automation.act(element, action)
    }

    fn pointer(&mut self, action: &PointerAction) -> Result<(), PlatformError> {
        input::pointer(action)
    }

    fn type_text(&mut self, text: &str) -> Result<(), PlatformError> {
        input::type_text(text)
    }

    fn press_keys(&mut self, combo: &KeyCombo, repeat: u32) -> Result<(), PlatformError> {
        input::press_keys(combo, repeat)
    }

    fn clipboard_text(&mut self) -> Result<Option<String>, PlatformError> {
        clipboard::text()
    }

    fn set_clipboard_text(&mut self, text: &str) -> Result<(), PlatformError> {
        clipboard::set_text(text)
    }

    fn launch(&mut self, request: &LaunchRequest) -> Result<u32, PlatformError> {
        launch::launch(request)
    }

    fn activate(&mut self, target: &AppTarget) -> Result<(), PlatformError> {
        apps::activate(target)
    }

    fn quit(&mut self, target: &AppTarget, force: bool) -> Result<(), PlatformError> {
        apps::quit(target, force)
    }
}
