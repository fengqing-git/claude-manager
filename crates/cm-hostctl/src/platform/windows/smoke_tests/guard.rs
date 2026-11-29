//! The guard: its tray icon, menu and stop shortcut, and cleanup when the views end.

#![allow(unsafe_code)]

use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, mpsc};
use std::thread;
use std::time::{Duration, Instant};

use windows::Win32::Foundation::{HWND, LPARAM, WPARAM};
use windows::Win32::UI::HiDpi::GetDpiForSystem;
use windows::Win32::UI::Input::KeyboardAndMouse::{
    MOD_ALT, MOD_CONTROL, MOD_SHIFT, RegisterHotKey, UnregisterHotKey, VK_OEM_PERIOD,
};
use windows::Win32::UI::Shell::{NOTIFYICONIDENTIFIER, Shell_NotifyIconGetRect};
use windows::Win32::UI::WindowsAndMessaging::{FindWindowW, PostMessageW, WM_CONTEXTMENU};

use super::fail;
use crate::platform::windows::WindowsDesktop;
use crate::platform::windows::guard::{TRAY_CALLBACK, TRAY_ICON_ID, WINDOW_CLASS};
use crate::platform::{
    Desktop, GuardView, Modifiers, MouseButton, Point, PointerAction, parse_key_combo,
};

/// Where the test opens the menu: mid-screen, so it fits above the anchor.
const MENU_ANCHOR: (i32, i32) = (1200, 1000);

#[test]
#[ignore = "shows a tray icon and presses the global stop shortcut; see the module docs"]
fn smoke_guard() {
    let mut desktop = WindowsDesktop::new();
    let stops = Arc::new(AtomicUsize::new(0));
    let (views, receiver) = mpsc::channel();
    views
        .send(view("Claude is controlling this computer (smoke test)"))
        .unwrap();
    let counter = Arc::clone(&stops);
    let stop = Box::new(move || {
        counter.fetch_add(1, Ordering::SeqCst);
    });
    let guard = thread::spawn(move || crate::platform::run_guard(receiver, stop));
    let window = wait_until(guard_window).expect("the guard opens its window");
    let mut failures = Vec::new();
    let mut step = |name: &str, outcome: Result<String, String>| match outcome {
        Ok(detail) => println!("PASS {name} {detail}"),
        Err(reason) => {
            println!("FAIL {name}: {reason}");
            failures.push(name.to_owned());
        }
    };

    step(
        "tray icon shown",
        wait_until(|| icon_rect(window)).ok_or("no icon".into()),
    );
    let combo = parse_key_combo("ctrl+alt+shift+.").unwrap();
    let pressed = desktop.press_keys(&combo, 1).map_err(fail);
    step("stop shortcut", pressed.and_then(|()| stopped(&stops, 1)));
    views
        .send(view("Claude is controlling this computer (updated)"))
        .unwrap();
    step(
        "status update keeps the icon",
        wait_until(|| icon_rect(window)).ok_or("no icon".into()),
    );
    step(
        "menu stop item",
        choose_stop_from_menu(&mut desktop, window).and_then(|_| stopped(&stops, 2)),
    );

    drop(views);
    let ended = wait_until(|| guard.is_finished().then_some(()));
    step(
        "ends when the views end",
        ended.ok_or("still running".into()).map(|()| String::new()),
    );
    let result = guard.join().unwrap();
    step("returns Ok", result.map(|()| String::new()).map_err(fail));
    let icon_gone = icon_rect(window).is_none();
    step(
        "icon removed",
        icon_gone.then(String::new).ok_or("icon still there".into()),
    );
    step(
        "shortcut released",
        shortcut_is_free()
            .then(String::new)
            .ok_or("still taken".into()),
    );
    assert!(failures.is_empty(), "failed: {failures:?}");
}

fn view(status: &str) -> GuardView {
    GuardView {
        status: status.to_owned(),
        stop_label: "Stop all".to_owned(),
    }
}

/// Opens the menu as a right click on the icon would, then clicks its bottom item.
fn choose_stop_from_menu(desktop: &mut WindowsDesktop, window: HWND) -> Result<String, String> {
    let (x, y) = MENU_ANCHOR;
    let anchor = (x as u16 as usize) | ((y as u16 as usize) << 16);
    let event = WM_CONTEXTMENU as isize | ((TRAY_ICON_ID as isize) << 16);
    // SAFETY: posts to the guard's own live window.
    unsafe { PostMessageW(Some(window), TRAY_CALLBACK, WPARAM(anchor), LPARAM(event)) }
        .map_err(|error| error.to_string())?;
    thread::sleep(Duration::from_millis(500));
    // The menu hangs up from the anchor with Stop at the bottom; aim 20 points into it.
    // SAFETY: a plain query.
    let scale = f64::from(unsafe { GetDpiForSystem() }) / 96.0;
    let item = Point {
        x: f64::from(x) + 40.0 * scale,
        y: f64::from(y) - 20.0 * scale,
    };
    let click = PointerAction::Click {
        at: item,
        button: MouseButton::Left,
        count: 1,
        modifiers: Modifiers::default(),
    };
    desktop.pointer(&click).map_err(fail)?;
    Ok(String::new())
}

fn stopped(stops: &AtomicUsize, expected: usize) -> Result<String, String> {
    wait_until(|| (stops.load(Ordering::SeqCst) >= expected).then_some(()))
        .map(|()| format!("stop called {} time(s)", stops.load(Ordering::SeqCst)))
        .ok_or(format!(
            "stop called {} time(s)",
            stops.load(Ordering::SeqCst)
        ))
}

fn guard_window() -> Option<HWND> {
    // SAFETY: looks up a window class name; no pointers kept.
    unsafe { FindWindowW(WINDOW_CLASS, None) }.ok()
}

fn icon_rect(window: HWND) -> Option<String> {
    let identifier = NOTIFYICONIDENTIFIER {
        cbSize: size_of::<NOTIFYICONIDENTIFIER>() as u32,
        hWnd: window,
        uID: TRAY_ICON_ID,
        ..Default::default()
    };
    // SAFETY: `identifier` is fully initialized with its size.
    let rect = unsafe { Shell_NotifyIconGetRect(&identifier) }.ok()?;
    Some(format!(
        "at {},{} to {},{}",
        rect.left, rect.top, rect.right, rect.bottom
    ))
}

/// Whether this thread can take Ctrl+Alt+Shift+. itself, i.e. the guard let it go.
fn shortcut_is_free() -> bool {
    let modifiers = MOD_CONTROL | MOD_ALT | MOD_SHIFT;
    // SAFETY: a thread hotkey, unregistered right away.
    unsafe {
        let taken = RegisterHotKey(None, 77, modifiers, u32::from(VK_OEM_PERIOD.0)).is_ok();
        if taken {
            let _ = UnregisterHotKey(None, 77);
        }
        taken
    }
}

fn wait_until<T>(mut probe: impl FnMut() -> Option<T>) -> Option<T> {
    let deadline = Instant::now() + Duration::from_secs(3);
    loop {
        if let Some(value) = probe() {
            return Some(value);
        }
        if Instant::now() >= deadline {
            return None;
        }
        thread::sleep(Duration::from_millis(25));
    }
}
