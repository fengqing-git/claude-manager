//! Claude Manager's own Dock icon. With 「在背景執行時隱藏 Dock 圖示」 on, the app becomes an
//! accessory app (no Dock icon, no ⌘Tab entry, no menu bar) while its main window is closed,
//! and the menu bar extra is the way back; every way of showing the window brings the icon
//! back first. A launch by the login item then starts that way too. Only macOS: on Windows,
//! hiding the window already takes its taskbar button away.

#[cfg(target_os = "macos")]
mod macos;
#[cfg(any(target_os = "macos", test))]
mod policy;

#[cfg(target_os = "macos")]
pub(crate) use self::macos::{
    DockIcon, before_show, follow, is_hidden, main_window_closed, refresh, starts_in_background,
    stay_in_background,
};

#[cfg(not(target_os = "macos"))]
mod elsewhere {
    use tauri::{AppHandle, Runtime};

    use crate::link::LinkEvent;

    pub(crate) fn follow<R: Runtime>(_app: &AppHandle<R>, _event: LinkEvent<'_>) -> bool {
        false
    }

    pub(crate) fn is_hidden<R: Runtime>(_app: &AppHandle<R>) -> bool {
        false
    }

    pub(crate) fn starts_in_background<R: Runtime>(
        _app: &AppHandle<R>,
        _is_login_launch: bool,
    ) -> bool {
        false
    }

    pub(crate) fn stay_in_background<R: Runtime>(_app: &AppHandle<R>) {}

    pub(crate) fn refresh<R: Runtime>(_app: &AppHandle<R>) {}

    pub(crate) fn main_window_closed<R: Runtime>(_app: &AppHandle<R>, _was_full_screen: bool) {}

    pub(crate) fn before_show<R: Runtime>(_app: &AppHandle<R>) {}
}

#[cfg(not(target_os = "macos"))]
pub(crate) use self::elsewhere::{
    before_show, follow, is_hidden, main_window_closed, refresh, starts_in_background,
    stay_in_background,
};
