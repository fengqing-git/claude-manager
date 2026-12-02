//! The macOS desktop: ScreenCaptureKit, CoreGraphics, Accessibility and AppKit.
//!
//! Everything here runs on the main thread (see [`super::Desktop`]) without a running
//! NSApplication; `main_loop` services the main run loop where a framework needs it.

mod accessibility;
mod apps;
mod capture;
mod cf_values;
mod clipboard;
mod displays;
mod guard;
mod input;
mod main_loop;
mod pixels;
mod session;
mod system;
mod windows;

use std::collections::{HashMap, HashSet};

use objc2_core_graphics::CGMainDisplayID;

use super::{
    AppInfo, AppTarget, CaptureTarget, CheckAnswer, Desktop, Display, ElementRef, Frame, KeyCombo,
    LaunchRequest, Permissions, PlatformError, Point, PointerAction, SystemInfo, TreeLimits,
    UiAction, UiNode, UiQuery, UiTarget, WindowInfo,
};
use accessibility::Accessibility;
use session::ScreenAccess;
use windows::ListedWindow;

pub(crate) use guard::run_guard;

/// The permissions, without AppKit: it aborts a process the window server turns away.
pub(crate) fn check() -> CheckAnswer {
    if session::is_lost() {
        CheckAnswer::GuiSessionLost
    } else {
        CheckAnswer::Active(system::permissions())
    }
}

/// This Mac's desktop, or one that explains why the screen is out of reach while commands
/// still work.
pub(crate) fn desktop() -> Box<dyn Desktop> {
    if session::is_lost() {
        Box::new(LostSession::new())
    } else {
        Box::new(MacDesktop::new())
    }
}

super::stub::refusing_desktop!(LostSession, session_lost, system::info);

fn session_lost(_: &'static str) -> PlatformError {
    PlatformError::GuiSessionLost
}

pub(crate) struct MacDesktop {
    accessibility: Accessibility,
    screen: ScreenAccess,
}

impl MacDesktop {
    pub(crate) fn new() -> Self {
        // Connects to the window server before ScreenCaptureKit is used; it asserts when a
        // process without that connection asks it for content.
        let _ = CGMainDisplayID();
        apps::stay_in_background();
        Self {
            accessibility: Accessibility::new(),
            screen: ScreenAccess::of_this_login(),
        }
    }
}

impl Desktop for MacDesktop {
    fn system(&mut self) -> SystemInfo {
        system::info()
    }

    fn permissions(&mut self) -> Permissions {
        system::permissions()
    }

    fn ensure_screen(&mut self) -> Result<(), PlatformError> {
        self.screen.ensure()
    }

    fn displays(&mut self) -> Result<Vec<Display>, PlatformError> {
        displays::list()
    }

    fn windows(&mut self) -> Result<Vec<WindowInfo>, PlatformError> {
        let listed = windows::all();
        let frontmost = apps::frontmost_pid();
        let minimized = if system::has_accessibility() {
            minimized_windows(&listed)
        } else {
            HashSet::new()
        };
        Ok(windows::select(listed, frontmost, |window| {
            minimized.contains(&window.id)
        }))
    }

    fn apps(&mut self) -> Result<Vec<AppInfo>, PlatformError> {
        Ok(apps::list())
    }

    fn capture(&mut self, target: &CaptureTarget) -> Result<Frame, PlatformError> {
        self.screen.ensure()?;
        capture::capture(target)
    }

    fn cursor(&mut self) -> Result<Point, PlatformError> {
        input::cursor()
    }

    fn owner_at(&mut self, point: Point) -> Result<Option<u32>, PlatformError> {
        self.screen.ensure()?;
        Ok(system::has_accessibility()
            .then(|| accessibility::owner_at(point))
            .flatten())
    }

    fn ui_tree(
        &mut self,
        target: &UiTarget,
        limits: TreeLimits,
    ) -> Result<Vec<UiNode>, PlatformError> {
        self.screen.ensure()?;
        self.accessibility.tree(target, limits)
    }

    fn ui_find(
        &mut self,
        target: &UiTarget,
        query: &UiQuery,
        limit: usize,
    ) -> Result<Vec<UiNode>, PlatformError> {
        self.screen.ensure()?;
        self.accessibility.find(target, query, limit)
    }

    fn ui_act(&mut self, element: ElementRef, action: &UiAction) -> Result<(), PlatformError> {
        self.screen.ensure()?;
        self.accessibility.act(element, action)
    }

    fn pointer(&mut self, action: &PointerAction) -> Result<(), PlatformError> {
        self.screen.ensure()?;
        input::pointer(action)
    }

    fn type_text(&mut self, text: &str) -> Result<(), PlatformError> {
        self.screen.ensure()?;
        input::type_text(text)
    }

    fn press_keys(&mut self, combo: &KeyCombo, repeat: u32) -> Result<(), PlatformError> {
        self.screen.ensure()?;
        input::press_keys(combo, repeat)
    }

    fn clipboard_text(&mut self) -> Result<Option<String>, PlatformError> {
        Ok(clipboard::text())
    }

    fn set_clipboard_text(&mut self, text: &str) -> Result<(), PlatformError> {
        clipboard::set_text(text)
    }

    fn launch(&mut self, request: &LaunchRequest) -> Result<u32, PlatformError> {
        apps::launch(request)
    }

    fn activate(&mut self, target: &AppTarget) -> Result<(), PlatformError> {
        self.screen.ensure()?;
        apps::activate(target)
    }

    fn quit(&mut self, target: &AppTarget, force: bool) -> Result<(), PlatformError> {
        apps::quit(target, force)
    }
}

/// Ids of minimized windows, asking only apps with a Dock presence that have normal windows
/// off screen.
fn minimized_windows(listed: &[ListedWindow]) -> HashSet<u32> {
    let regular: HashSet<i32> = apps::regular_pids().into_iter().collect();
    let mut off_screen: HashMap<i32, Vec<&ListedWindow>> = HashMap::new();
    for window in listed {
        if window.is_normal() && !window.is_on_screen && regular.contains(&window.pid) {
            off_screen.entry(window.pid).or_default().push(window);
        }
    }
    off_screen
        .into_iter()
        .flat_map(|(pid, windows)| accessibility::minimized_windows(pid, &windows))
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::platform::{Key, Modifiers, MouseButton};
    use session::Screen;

    /// The arguments would do nothing even if a refusal were missing.
    #[test]
    fn a_locked_screen_is_neither_read_nor_controlled() {
        let mut desktop = MacDesktop {
            accessibility: Accessibility::new(),
            screen: ScreenAccess::reading(|| Screen::Locked),
        };
        let nowhere = Point {
            x: f64::NAN,
            y: f64::NAN,
        };
        let limits = TreeLimits {
            max_depth: 1,
            max_nodes: 1,
        };
        let nobody = UiTarget::App(u32::MAX);
        let drag = PointerAction::Drag {
            path: Vec::new(),
            button: MouseButton::Left,
            duration_ms: 0,
            modifiers: Modifiers::default(),
        };
        let combo = KeyCombo {
            modifiers: Modifiers::default(),
            key: Key::Escape,
        };
        let refusals = [
            desktop.ensure_screen().err(),
            desktop.capture(&CaptureTarget::Window(u64::MAX)).err(),
            desktop.owner_at(nowhere).err(),
            desktop.ui_tree(&nobody, limits).err(),
            desktop.ui_find(&nobody, &UiQuery::default(), 1).err(),
            desktop.ui_act(ElementRef(0), &UiAction::Press).err(),
            desktop.pointer(&drag).err(),
            desktop.type_text("").err(),
            desktop.press_keys(&combo, 0).err(),
            desktop.activate(&AppTarget::Pid(u32::MAX)).err(),
        ];
        for (index, refusal) in refusals.into_iter().enumerate() {
            let refusal = refusal.map(|error| error.to_string()).unwrap_or_default();
            assert!(refusal.contains("screen is locked"), "{index}: {refusal}");
        }
    }
}
