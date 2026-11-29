//! Windows, apps, activation and screenshots.

#![allow(unsafe_code)]

use std::thread;
use std::time::Duration;

use windows::Win32::Foundation::HWND;
use windows::Win32::UI::WindowsAndMessaging::{SW_MINIMIZE, ShowWindow};

use super::{Session, fail};
use crate::platform::{AppTarget, CaptureTarget, Desktop, PlatformError};

pub(super) fn check(session: &mut Session) {
    session.step("displays", |session| {
        let displays = session.desktop.displays().map_err(fail)?;
        let mains = displays.iter().filter(|display| display.is_main).count();
        let ok = mains == 1 && displays.iter().all(|display| display.scale == 1.0);
        ok.then(|| format!("{displays:?}"))
            .ok_or(format!("{displays:?}"))
    });
    session.step("windows", |session| {
        let windows = session.desktop.windows().map_err(fail)?;
        let probe = windows
            .iter()
            .find(|info| info.id == session.window)
            .ok_or("probe not listed")?;
        let ok = probe.pid == session.pid
            && probe.title == "cm-hostctl probe"
            && probe.app == "probe_app_windows";
        ok.then(|| format!("{} windows; probe {probe:?}", windows.len()))
            .ok_or(format!("{probe:?}"))
    });
    session.step("apps", |session| {
        let apps = session.desktop.apps().map_err(fail)?;
        let probe = apps
            .iter()
            .find(|app| app.pid == session.pid)
            .ok_or("probe not listed")?;
        let ok = probe.name == "probe_app_windows"
            && probe
                .path
                .as_deref()
                .is_some_and(|path| path.ends_with("probe_app_windows.exe"));
        ok.then(|| format!("{} apps; probe {probe:?}", apps.len()))
            .ok_or(format!("{probe:?}"))
    });
    session.step("activate", |session| {
        session
            .desktop
            .activate(&AppTarget::Pid(session.pid))
            .map_err(fail)?;
        let windows = session.desktop.windows().map_err(fail)?;
        let focused = windows
            .iter()
            .any(|info| info.id == session.window && info.is_focused);
        focused
            .then(String::new)
            .ok_or("probe is not in front".to_owned())
    });
    session.step("owner_at the probe's pad", |session| {
        let pad = session.in_pad(10.0, 10.0);
        match session.desktop.owner_at(pad).map_err(fail)? {
            Some(pid) if pid == session.pid => Ok(format!("pid {pid}")),
            other => Err(format!("{other:?}")),
        }
    });
    session.step(
        "minimized: refused capture, then activate restores it",
        |session| {
            let hwnd = HWND(std::ptr::without_provenance_mut(session.window as usize));
            // SAFETY: minimizes our own probe window.
            let _ = unsafe { ShowWindow(hwnd, SW_MINIMIZE) };
            thread::sleep(Duration::from_millis(400));
            match session
                .desktop
                .capture(&CaptureTarget::Window(session.window))
            {
                Err(PlatformError::Failed(message)) if message.contains("minimized") => {}
                other => return Err(format!("capture of a minimized window: {other:?}")),
            }
            let target = AppTarget::Pid(session.pid);
            session.desktop.activate(&target).map_err(fail)?;
            thread::sleep(Duration::from_millis(400));
            let windows = session.desktop.windows().map_err(fail)?;
            let probe = windows.iter().find(|info| info.id == session.window);
            probe
                .filter(|probe| probe.is_focused && !probe.is_minimized)
                .map(|_| String::new())
                .ok_or(format!("{probe:?}"))
        },
    );
    session.step("capture window", |session| {
        let frame = session
            .desktop
            .capture(&CaptureTarget::Window(session.window))
            .map_err(fail)?;
        let first = &frame.rgba[..4];
        let varied = frame
            .rgba
            .as_chunks::<4>()
            .0
            .iter()
            .any(|pixel| pixel != first);
        let sized = f64::from(frame.width) == frame.bounds.width
            && frame.rgba.len() == (frame.width * frame.height * 4) as usize;
        let image = image::RgbaImage::from_raw(frame.width, frame.height, frame.rgba.clone())
            .ok_or("bad frame")?;
        image
            .save(session.folder.join("probe.png"))
            .map_err(|error| error.to_string())?;
        (varied && sized)
            .then(|| format!("{frame:?}"))
            .ok_or(format!("{frame:?}"))
    });
    session.step("capture display", |session| {
        let displays = session.desktop.displays().map_err(fail)?;
        let display = displays
            .into_iter()
            .find(|display| display.is_main)
            .ok_or("no main display")?;
        let frame = session
            .desktop
            .capture(&CaptureTarget::Display(display.id))
            .map_err(fail)?;
        let ok = f64::from(frame.width) == display.bounds.width
            && f64::from(frame.height) == display.bounds.height;
        ok.then(|| format!("{frame:?}"))
            .ok_or(format!("{frame:?} vs {display:?}"))
    });
    session.step("capture region", |session| {
        let pad = session.pad;
        let frame = session
            .desktop
            .capture(&CaptureTarget::Region(pad))
            .map_err(fail)?;
        let ok = frame.width == pad.width as u32 && frame.bounds.x == pad.x;
        ok.then(|| format!("{frame:?}")).ok_or(format!("{frame:?}"))
    });
    session.step(
        "capture of a window that does not exist",
        |session| match session.desktop.capture(&CaptureTarget::Window(1)) {
            Err(PlatformError::NotFound(what)) => Ok(what),
            other => Err(format!("{other:?}")),
        },
    );
}
