//! The window server's list of windows.
//!
//! Titles come from the window server only with Screen Recording; without it they are
//! empty, which the tools report as such.

#![allow(unsafe_code)]

use objc2_core_foundation::{CFArray, CFDictionary, CFRetained, CFString, CFType, CGRect};
use objc2_core_graphics::{
    CGRectMakeWithDictionaryRepresentation, CGWindowID, CGWindowListCopyWindowInfo,
    CGWindowListOption, kCGWindowAlpha, kCGWindowBounds, kCGWindowIsOnscreen, kCGWindowLayer,
    kCGWindowName, kCGWindowNumber, kCGWindowOwnerName, kCGWindowOwnerPID,
};

use super::super::{Rect, WindowInfo};
use super::cf_values;

/// One entry of the window server's list.
#[derive(Debug, Clone, PartialEq)]
pub(super) struct ListedWindow {
    pub(super) id: CGWindowID,
    pub(super) pid: i32,
    pub(super) owner: String,
    pub(super) title: String,
    pub(super) bounds: Rect,
    pub(super) layer: i64,
    pub(super) alpha: f64,
    pub(super) is_on_screen: bool,
}

impl ListedWindow {
    /// An ordinary document or app window: the normal level, visible, with an area.
    pub(super) fn is_normal(&self) -> bool {
        self.layer == 0 && self.alpha > 0.0 && self.bounds.width >= 1.0 && self.bounds.height >= 1.0
    }
}

/// Every window, front to back, desktop icons and wallpaper left out.
pub(super) fn all() -> Vec<ListedWindow> {
    copy(
        CGWindowListOption::OptionAll | CGWindowListOption::ExcludeDesktopElements,
        0,
    )
}

/// The window with this id, wherever it is.
pub(super) fn find(id: u64) -> Option<ListedWindow> {
    let id = CGWindowID::try_from(id).ok()?;
    copy(CGWindowListOption::OptionIncludingWindow, id)
        .into_iter()
        .find(|window| window.id == id)
}

/// Normal windows, front to back. On-screen windows are always listed; off-screen ones only
/// when `is_minimized` says so, since the rest are hidden helpers or windows of other Spaces
/// that nothing can act on.
pub(super) fn select(
    listed: Vec<ListedWindow>,
    frontmost_pid: Option<i32>,
    mut is_minimized: impl FnMut(&ListedWindow) -> bool,
) -> Vec<WindowInfo> {
    let mut has_focus = false;
    let mut selected = Vec::new();
    for window in listed.into_iter().filter(ListedWindow::is_normal) {
        let is_minimized = !window.is_on_screen && is_minimized(&window);
        if !window.is_on_screen && !is_minimized {
            continue;
        }
        let is_focused = !has_focus && window.is_on_screen && Some(window.pid) == frontmost_pid;
        has_focus |= is_focused;
        selected.push(WindowInfo {
            id: u64::from(window.id),
            pid: u32::try_from(window.pid).unwrap_or_default(),
            app: window.owner,
            title: window.title,
            bounds: window.bounds,
            is_focused,
            is_minimized,
            is_on_screen: window.is_on_screen,
        });
    }
    selected
}

fn copy(option: CGWindowListOption, relative_to: CGWindowID) -> Vec<ListedWindow> {
    let Some(list) = CGWindowListCopyWindowInfo(option, relative_to) else {
        return Vec::new();
    };
    // SAFETY: CGWindowListCopyWindowInfo returns an array of dictionaries.
    let list: &CFArray<CFDictionary> = unsafe { list.cast_unchecked() };
    let keys = Keys::new();
    list.iter()
        .filter_map(|entry| parse(&entry, &keys))
        .collect()
}

/// The window-info keys this module reads.
struct Keys {
    number: &'static CFString,
    owner_pid: &'static CFString,
    owner_name: &'static CFString,
    name: &'static CFString,
    bounds: &'static CFString,
    layer: &'static CFString,
    alpha: &'static CFString,
    is_on_screen: &'static CFString,
}

impl Keys {
    fn new() -> Self {
        // SAFETY: the kCGWindow* keys are immutable CFString constants CoreGraphics
        // initialises before any code runs.
        unsafe {
            Self {
                number: kCGWindowNumber,
                owner_pid: kCGWindowOwnerPID,
                owner_name: kCGWindowOwnerName,
                name: kCGWindowName,
                bounds: kCGWindowBounds,
                layer: kCGWindowLayer,
                alpha: kCGWindowAlpha,
                is_on_screen: kCGWindowIsOnscreen,
            }
        }
    }
}

fn parse(entry: &CFDictionary, keys: &Keys) -> Option<ListedWindow> {
    let get = |key: &CFString| cf_values::lookup(entry, key);
    let id = get(keys.number).as_deref().and_then(cf_values::integer)?;
    let pid = get(keys.owner_pid)
        .as_deref()
        .and_then(cf_values::integer)?;
    let bounds = get(keys.bounds).and_then(bounds)?;
    Some(ListedWindow {
        id: CGWindowID::try_from(id).ok()?,
        pid: i32::try_from(pid).ok()?,
        owner: text(get(keys.owner_name)),
        title: text(get(keys.name)),
        bounds,
        layer: get(keys.layer)
            .as_deref()
            .and_then(cf_values::integer)
            .unwrap_or_default(),
        alpha: get(keys.alpha)
            .as_deref()
            .and_then(cf_values::float)
            .unwrap_or(1.0),
        is_on_screen: get(keys.is_on_screen)
            .as_deref()
            .and_then(cf_values::boolean)
            .unwrap_or(false),
    })
}

fn text(value: Option<CFRetained<CFType>>) -> String {
    value
        .as_deref()
        .and_then(cf_values::string)
        .unwrap_or_default()
}

fn bounds(value: CFRetained<CFType>) -> Option<Rect> {
    let dictionary = value.downcast_ref::<CFDictionary>()?;
    let mut rect = CGRect::default();
    // SAFETY: `rect` is a valid out-pointer and `dictionary` a live CFDictionary.
    let is_valid = unsafe { CGRectMakeWithDictionaryRepresentation(Some(dictionary), &mut rect) };
    is_valid.then(|| cf_values::rect(rect))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn window(id: u32, pid: i32, is_on_screen: bool) -> ListedWindow {
        ListedWindow {
            id,
            pid,
            owner: format!("App {pid}"),
            title: format!("Window {id}"),
            bounds: Rect {
                x: 0.0,
                y: 0.0,
                width: 800.0,
                height: 600.0,
            },
            layer: 0,
            alpha: 1.0,
            is_on_screen,
        }
    }

    #[test]
    fn keeps_normal_on_screen_windows_and_minimized_ones_in_order() {
        let mut menu = window(1, 10, true);
        menu.layer = 24;
        let mut invisible = window(2, 10, true);
        invisible.alpha = 0.0;
        let listed = vec![
            menu,
            invisible,
            window(3, 20, true),
            window(4, 10, true),
            window(5, 10, false),
            window(6, 30, false),
        ];
        let selected = select(listed, Some(10), |window| window.id == 5);
        let ids: Vec<u64> = selected.iter().map(|window| window.id).collect();
        assert_eq!(ids, [3, 4, 5]);
        assert!(selected[2].is_minimized && !selected[2].is_on_screen);
    }

    #[test]
    fn focuses_the_frontmost_apps_first_visible_window_only() {
        let listed = vec![
            window(1, 20, true),
            window(2, 10, true),
            window(3, 10, true),
        ];
        let selected = select(listed, Some(10), |_| false);
        let focused: Vec<bool> = selected.iter().map(|window| window.is_focused).collect();
        assert_eq!(focused, [false, true, false]);
    }
}
