//! A desktop that can do nothing: for platforms not implemented, and on macOS for a process
//! the window server no longer serves.

/// Implements [`super::Desktop`] for `$name` by refusing everything with `$refuse(what)`.
/// `$system` describes the computer; by default only the platform's name is known.
macro_rules! refusing_desktop {
    ($name:ident, $refuse:path) => {
        $crate::platform::stub::refusing_desktop!(
            $name,
            $refuse,
            $crate::platform::stub::platform_only
        );
    };
    ($name:ident, $refuse:path, $system:path) => {
        pub(crate) struct $name;

        impl $name {
            pub(crate) fn new() -> Self {
                Self
            }
        }

        impl $crate::platform::Desktop for $name {
            fn system(&mut self) -> $crate::platform::SystemInfo {
                $system()
            }
            fn permissions(&mut self) -> $crate::platform::Permissions {
                $crate::platform::Permissions::default()
            }
            fn ensure_screen(&mut self) -> Result<(), $crate::platform::PlatformError> {
                Err($refuse("the screen"))
            }
            fn displays(
                &mut self,
            ) -> Result<Vec<$crate::platform::Display>, $crate::platform::PlatformError> {
                Err($refuse("displays"))
            }
            fn windows(
                &mut self,
            ) -> Result<Vec<$crate::platform::WindowInfo>, $crate::platform::PlatformError> {
                Err($refuse("windows"))
            }
            fn apps(
                &mut self,
            ) -> Result<Vec<$crate::platform::AppInfo>, $crate::platform::PlatformError> {
                Err($refuse("applications"))
            }
            fn capture(
                &mut self,
                _: &$crate::platform::CaptureTarget,
            ) -> Result<$crate::platform::Frame, $crate::platform::PlatformError> {
                Err($refuse("screenshots"))
            }
            fn cursor(
                &mut self,
            ) -> Result<$crate::platform::Point, $crate::platform::PlatformError> {
                Err($refuse("the pointer"))
            }
            fn owner_at(
                &mut self,
                _point: $crate::platform::Point,
            ) -> Result<Option<u32>, $crate::platform::PlatformError> {
                Ok(None)
            }
            fn ui_tree(
                &mut self,
                _: &$crate::platform::UiTarget,
                _: $crate::platform::TreeLimits,
            ) -> Result<Vec<$crate::platform::UiNode>, $crate::platform::PlatformError> {
                Err($refuse("the interface tree"))
            }
            fn ui_find(
                &mut self,
                _: &$crate::platform::UiTarget,
                _: &$crate::platform::UiQuery,
                _: usize,
            ) -> Result<Vec<$crate::platform::UiNode>, $crate::platform::PlatformError> {
                Err($refuse("the interface tree"))
            }
            fn ui_act(
                &mut self,
                _: $crate::platform::ElementRef,
                _: &$crate::platform::UiAction,
            ) -> Result<(), $crate::platform::PlatformError> {
                Err($refuse("interface actions"))
            }
            fn pointer(
                &mut self,
                _: &$crate::platform::PointerAction,
            ) -> Result<(), $crate::platform::PlatformError> {
                Err($refuse("the mouse"))
            }
            fn type_text(&mut self, _: &str) -> Result<(), $crate::platform::PlatformError> {
                Err($refuse("typing"))
            }
            fn press_keys(
                &mut self,
                _: &$crate::platform::KeyCombo,
                _: u32,
            ) -> Result<(), $crate::platform::PlatformError> {
                Err($refuse("keys"))
            }
            fn clipboard_text(
                &mut self,
            ) -> Result<Option<String>, $crate::platform::PlatformError> {
                Err($refuse("the clipboard"))
            }
            fn set_clipboard_text(
                &mut self,
                _: &str,
            ) -> Result<(), $crate::platform::PlatformError> {
                Err($refuse("the clipboard"))
            }
            fn launch(
                &mut self,
                _: &$crate::platform::LaunchRequest,
            ) -> Result<u32, $crate::platform::PlatformError> {
                Err($refuse("launching applications"))
            }
            fn activate(
                &mut self,
                _: &$crate::platform::AppTarget,
            ) -> Result<(), $crate::platform::PlatformError> {
                Err($refuse("activating applications"))
            }
            fn quit(
                &mut self,
                _: &$crate::platform::AppTarget,
                _: bool,
            ) -> Result<(), $crate::platform::PlatformError> {
                Err($refuse("quitting applications"))
            }
        }
    };
}

pub(crate) use refusing_desktop;

/// All a desktop that refuses everything knows about the computer.
#[cfg_attr(target_os = "macos", allow(dead_code))]
pub(crate) fn platform_only() -> super::SystemInfo {
    super::SystemInfo {
        os: std::env::consts::OS.to_owned(),
        machine: std::env::consts::ARCH.to_owned(),
    }
}
