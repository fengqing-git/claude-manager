//! The shell's properties of one window: the taskbar group it shows in, and what pinning that
//! group relaunches. The shell keeps each value on the window as soon as it is set.
#![allow(unsafe_code)]

use std::mem::ManuallyDrop;

use tauri::WebviewWindow;
use windows::Win32::Foundation::{HWND, PROPERTYKEY, VARIANT_TRUE};
use windows::Win32::Storage::EnhancedStorage::{
    PKEY_AppUserModel_ID, PKEY_AppUserModel_PreventPinning, PKEY_AppUserModel_RelaunchCommand,
    PKEY_AppUserModel_RelaunchDisplayNameResource, PKEY_AppUserModel_RelaunchIconResource,
};
use windows::Win32::System::Com::StructuredStorage::{
    PROPVARIANT, PROPVARIANT_0, PROPVARIANT_0_0, PROPVARIANT_0_0_0, PropVariantClear,
};
use windows::Win32::System::Variant::{VARENUM, VT_BOOL, VT_LPWSTR};
use windows::Win32::UI::Shell::PropertiesSystem::{IPropertyStore, SHGetPropertyStoreForWindow};
use windows::Win32::UI::Shell::SHStrDupW;
use windows::core::{HSTRING, PCWSTR};

use super::{TaskbarError, TaskbarIdentity};

/// Every property [`apply`] sets, in its order: Microsoft wants `PreventPinning` set before the
/// id, and the id goes last so the window joins the group with the rest in place.
const KEYS: [PROPERTYKEY; 5] = [
    PKEY_AppUserModel_RelaunchCommand,
    PKEY_AppUserModel_RelaunchDisplayNameResource,
    PKEY_AppUserModel_RelaunchIconResource,
    PKEY_AppUserModel_PreventPinning,
    PKEY_AppUserModel_ID,
];

/// Moves `window` into the taskbar group of `identity`, whose pin relaunches its command under
/// its name and icon. Without an icon the group cannot be pinned, which also makes the shell
/// ignore the command.
///
/// Call it on the main thread (`run_on_main_thread`): the property store is a COM object, and
/// Tauri and WebView2 have initialized COM there. Before showing the window if it can be,
/// since a window already shown first appears in Claude Manager's group and then moves.
pub(crate) fn apply(
    window: &WebviewWindow,
    identity: &TaskbarIdentity,
) -> Result<(), TaskbarError> {
    apply_to(handle(window)?, identity)
}

/// Takes the properties off `window` again. Microsoft: a window's properties must be removed
/// before it closes, or the system never gets their resources back; so call it on the main
/// thread before destroying the window. Best effort.
pub(crate) fn clear(window: &WebviewWindow) {
    if let Err(error) = handle(window).and_then(clear_from) {
        tracing::debug!(
            ?error,
            "could not clear a desktop window's taskbar properties"
        );
    }
}

fn handle(window: &WebviewWindow) -> Result<HWND, TaskbarError> {
    let handle = window.hwnd().map_err(TaskbarError::Window)?;
    Ok(HWND(handle.0))
}

/// Stops at the first failure: the id comes last, so a window whose relaunch properties are
/// not all in place stays in Claude Manager's group rather than pinning as plain Claude Manager.
fn apply_to(window: HWND, identity: &TaskbarIdentity) -> Result<(), TaskbarError> {
    let (icon, prevent_pinning) = match &identity.icon_resource {
        Some(icon) => (Variant::text(icon)?, Variant::empty()),
        None => (Variant::empty(), Variant::flag()),
    };
    let values = [
        Variant::text(&identity.relaunch_command)?,
        Variant::text(&identity.display_name)?,
        icon,
        prevent_pinning,
        Variant::text(&identity.app_id)?,
    ];
    let store = store_of(window)?;
    for (key, value) in KEYS.iter().zip(&values) {
        set(&store, key, value)?;
    }
    commit(&store)
}

/// Tries every key even after one fails, so as little as possible is left behind.
fn clear_from(window: HWND) -> Result<(), TaskbarError> {
    let store = store_of(window)?;
    let empty = Variant::empty();
    let mut cleared = Ok(());
    for key in &KEYS {
        cleared = cleared.and(set(&store, key, &empty));
    }
    cleared.and(commit(&store))
}

fn store_of(window: HWND) -> Result<IPropertyStore, TaskbarError> {
    // SAFETY: the handle is a live window of this process; the store holds its own reference.
    unsafe { SHGetPropertyStoreForWindow(window) }.map_err(TaskbarError::Shell)
}

fn set(store: &IPropertyStore, key: &PROPERTYKEY, value: &Variant) -> Result<(), TaskbarError> {
    // SAFETY: both point at live values for the call, and the store copies the value.
    unsafe { store.SetValue(key, value.as_ptr()) }.map_err(TaskbarError::Shell)
}

/// The window's store keeps each value as it is set and has nothing to commit, which does no
/// harm.
fn commit(store: &IPropertyStore) -> Result<(), TaskbarError> {
    // SAFETY: a live store.
    unsafe { store.Commit() }.map_err(TaskbarError::Shell)
}

/// A property value, freed with `PropVariantClear` when dropped.
struct Variant(PROPVARIANT);

impl Variant {
    /// VT_EMPTY, which removes a property.
    fn empty() -> Self {
        Self(PROPVARIANT::default())
    }

    /// VT_LPWSTR in memory from the COM allocator: the shell takes these keys only as such
    /// strings (the `windows` crate's own conversion makes a BSTR).
    fn text(text: &str) -> Result<Self, TaskbarError> {
        let text = HSTRING::from(text);
        // SAFETY: the string is NUL-terminated and lives through the call, which copies it
        // into memory from the COM allocator; `PropVariantClear` frees that copy.
        let copy = unsafe { SHStrDupW(PCWSTR(text.as_ptr())) }.map_err(TaskbarError::Shell)?;
        Ok(Self::of(VT_LPWSTR, PROPVARIANT_0_0_0 { pwszVal: copy }))
    }

    /// VT_BOOL, true.
    fn flag() -> Self {
        Self::of(
            VT_BOOL,
            PROPVARIANT_0_0_0 {
                boolVal: VARIANT_TRUE,
            },
        )
    }

    fn of(kind: VARENUM, value: PROPVARIANT_0_0_0) -> Self {
        Self(PROPVARIANT {
            Anonymous: PROPVARIANT_0 {
                Anonymous: ManuallyDrop::new(PROPVARIANT_0_0 {
                    vt: kind,
                    wReserved1: 0,
                    wReserved2: 0,
                    wReserved3: 0,
                    Anonymous: value,
                }),
            },
        })
    }

    fn as_ptr(&self) -> *const PROPVARIANT {
        &self.0
    }
}

impl Drop for Variant {
    fn drop(&mut self) {
        // SAFETY: the value is empty, a flag, or a string from the COM allocator that only this
        // value owns, which is what `PropVariantClear` frees.
        if let Err(error) = unsafe { PropVariantClear(&mut self.0) } {
            tracing::debug!(%error, "could not free a property value");
        }
    }
}

#[cfg(test)]
mod tests {
    use std::path::Path;

    use cm_model::{DesktopApp, Profile};
    use windows::Win32::System::Com::StructuredStorage::{
        PropVariantToBoolean, PropVariantToStringAlloc,
    };
    use windows::Win32::System::Com::{
        COINIT_APARTMENTTHREADED, CoInitializeEx, CoTaskMemFree, CoUninitialize,
    };
    use windows::Win32::System::Variant::VT_EMPTY;
    use windows_sys::Win32::Foundation::LocalFree;
    use windows_sys::Win32::UI::Shell::CommandLineToArgvW;

    use super::super::test_window::TestWindow;
    use super::*;
    use crate::desktop::status::AppKey;

    const ACCOUNT: &str = "0190c3a1-7b2c-7def-8a12-3456789abcde";

    fn identity(icon: Option<&str>) -> TaskbarIdentity {
        identity_of(AppKey::claude(ACCOUNT.parse().unwrap()), icon)
    }

    fn identity_of(key: AppKey, icon: Option<&str>) -> TaskbarIdentity {
        TaskbarIdentity::with_program(
            Profile::Dev,
            key,
            "帳號 Work",
            Path::new(r"D:\Claude Manager\claude-manager.exe"),
            icon.map(Path::new),
        )
        .unwrap()
    }

    fn kind(variant: &Variant) -> VARENUM {
        // SAFETY: every PROPVARIANT starts with its type.
        unsafe { variant.0.Anonymous.Anonymous.vt }
    }

    fn text_of(variant: &Variant) -> String {
        // SAFETY: reads a live value into a new COM string, freed right after.
        unsafe {
            let text = PropVariantToStringAlloc(variant.as_ptr()).unwrap();
            let read = text.to_string().unwrap();
            CoTaskMemFree(Some(text.0.cast_const().cast()));
            read
        }
    }

    /// Runs `check` with COM initialized on this thread, as the main thread has it.
    fn with_com(check: impl FnOnce()) {
        // SAFETY: once on this test's own thread, undone below after `check` let go of COM.
        unsafe { CoInitializeEx(None, COINIT_APARTMENTTHREADED) }.unwrap();
        check();
        // SAFETY: pairs with the call above.
        unsafe { CoUninitialize() };
    }

    fn read(window: HWND, key: &PROPERTYKEY) -> Variant {
        // SAFETY: a live window of this thread, and a store released before returning.
        unsafe {
            let store: IPropertyStore = SHGetPropertyStoreForWindow(window).unwrap();
            Variant(store.GetValue(key).unwrap())
        }
    }

    #[test]
    fn text_round_trips_as_a_com_string() {
        let value = Variant::text("Claude · 帳號").unwrap();
        assert_eq!(kind(&value), VT_LPWSTR);
        assert_eq!(text_of(&value), "Claude · 帳號");
        let flag = Variant::flag();
        assert_eq!(kind(&flag), VT_BOOL);
        // SAFETY: reads a live value.
        assert!(
            unsafe { PropVariantToBoolean(flag.as_ptr()) }
                .unwrap()
                .as_bool()
        );
        assert_eq!(kind(&Variant::empty()), VT_EMPTY);
    }

    #[test]
    fn window_takes_the_identity_and_gives_it_up_again() {
        with_com(|| {
            let window = TestWindow::new();
            let handle = HWND(window.raw());
            let identity = identity(Some(r"C:\icons\work.ico"));
            apply_to(handle, &identity).unwrap();
            assert_eq!(
                text_of(&read(handle, &PKEY_AppUserModel_ID)),
                identity.app_id
            );
            let command = read(handle, &PKEY_AppUserModel_RelaunchCommand);
            assert_eq!(kind(&command), VT_LPWSTR);
            assert_eq!(text_of(&command), identity.relaunch_command);
            assert_eq!(
                text_of(&read(
                    handle,
                    &PKEY_AppUserModel_RelaunchDisplayNameResource
                )),
                "Claude · 帳號 Work"
            );
            assert_eq!(
                text_of(&read(handle, &PKEY_AppUserModel_RelaunchIconResource)),
                r"C:\icons\work.ico,0"
            );
            assert_eq!(
                kind(&read(handle, &PKEY_AppUserModel_PreventPinning)),
                VT_EMPTY
            );
            clear_from(handle).unwrap();
            for key in &KEYS {
                assert_eq!(kind(&read(handle, key)), VT_EMPTY);
            }
            window.destroy();
        });
    }

    #[test]
    fn window_without_an_icon_cannot_be_pinned() {
        with_com(|| {
            let window = TestWindow::new();
            let handle = HWND(window.raw());
            apply_to(handle, &identity(Some(r"C:\icons\work.ico"))).unwrap();
            apply_to(handle, &identity(None)).unwrap();
            let prevented = read(handle, &PKEY_AppUserModel_PreventPinning);
            assert_eq!(kind(&prevented), VT_BOOL);
            // SAFETY: reads a live value.
            assert!(
                unsafe { PropVariantToBoolean(prevented.as_ptr()) }
                    .unwrap()
                    .as_bool()
            );
            assert_eq!(
                kind(&read(handle, &PKEY_AppUserModel_RelaunchIconResource)),
                VT_EMPTY
            );
            clear_from(handle).unwrap();
            window.destroy();
        });
    }

    #[test]
    fn a_chrome_window_takes_its_own_group_and_relaunch() {
        with_com(|| {
            let window = TestWindow::new();
            let handle = HWND(window.raw());
            let key = AppKey::new(ACCOUNT.parse().unwrap(), DesktopApp::Chrome);
            let chrome = identity_of(key, Some(r"C:\icons\work-chrome.ico"));
            apply_to(handle, &chrome).unwrap();
            let app_id = text_of(&read(handle, &PKEY_AppUserModel_ID));
            assert_eq!(app_id, chrome.app_id);
            assert!(
                app_id.starts_with("dev.zoe.claude-manager.dev.chrome."),
                "{app_id}"
            );
            assert_ne!(app_id, identity(None).app_id);
            assert!(
                text_of(&read(handle, &PKEY_AppUserModel_RelaunchCommand))
                    .ends_with(&format!(" --chrome {ACCOUNT}"))
            );
            assert_eq!(
                text_of(&read(
                    handle,
                    &PKEY_AppUserModel_RelaunchDisplayNameResource
                )),
                "Chrome · 帳號 Work"
            );
            clear_from(handle).unwrap();
            window.destroy();
        });
    }

    #[test]
    fn windows_reads_the_relaunch_command_back_into_the_same_arguments() {
        let account = ACCOUNT.parse().unwrap();
        let cases = [
            (r"D:\Claude Manager\claude-manager.exe", DesktopApp::Claude),
            (r"D:\odd\", DesktopApp::Claude),
            (r"D:\Claude Manager\claude-manager.exe", DesktopApp::Chrome),
        ];
        for (program, app) in cases {
            let key = AppKey::new(account, app);
            let identity =
                TaskbarIdentity::with_program(Profile::Prod, key, "Work", Path::new(program), None)
                    .unwrap();
            let line: Vec<u16> = identity
                .relaunch_command
                .encode_utf16()
                .chain([0])
                .collect();
            let mut count = 0;
            // SAFETY: a NUL-terminated line; the array it returns is freed with LocalFree.
            let parsed = unsafe {
                let array = CommandLineToArgvW(line.as_ptr(), &mut count);
                assert!(!array.is_null());
                let parsed: Vec<String> = (0..usize::try_from(count).unwrap())
                    .map(|index| {
                        let argument = *array.add(index);
                        let length = (0..).take_while(|at| *argument.add(*at) != 0).count();
                        String::from_utf16(std::slice::from_raw_parts(argument, length)).unwrap()
                    })
                    .collect();
                LocalFree(array.cast());
                parsed
            };
            let flag = match app {
                DesktopApp::Claude => super::super::RELAUNCH_FLAG,
                DesktopApp::Chrome => super::super::CHROME_RELAUNCH_FLAG,
            };
            assert_eq!(parsed, [program, flag, ACCOUNT]);
            assert_eq!(super::super::relaunch_target(&parsed), Some(key));
        }
    }
}
