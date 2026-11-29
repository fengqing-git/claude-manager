//! End-to-end checks of the Windows desktop against the probe window
//! (`examples/probe_app_windows.rs`) and of the guard. They move the real mouse and type
//! on the real keyboard, so they are ignored by default.
//!
//! Run them inside an interactive desktop session (not over SSH), with
//! `probe_app_windows.exe` in the same folder as the test executable:
//!
//! ```text
//! cm_hostctl-<hash>.exe --ignored --nocapture --test-threads=1 smoke_desktop smoke_guard
//! ```
//!
//! Each prints one PASS/FAIL line per capability with its timing. The desktop check saves
//! the probe window's screenshot as `probe.png` next to the executable and closes the probe
//! at the end. `uipi_refuses_input_to_an_elevated_window` needs a probe started as
//! administrator first; see `elevated.rs`.

mod elevated;
mod guard;
mod input;
mod interface;
mod screen;

use std::path::PathBuf;
use std::thread;
use std::time::{Duration, Instant};

use super::WindowsDesktop;
use crate::platform::{AppTarget, Desktop, LaunchRequest, PlatformError, Point, Rect, UiNode};

type Outcome = Result<String, String>;

/// The running probe and the desktop driving it.
struct Session {
    desktop: WindowsDesktop,
    folder: PathBuf,
    log: Log,
    pid: u32,
    window: u64,
    /// The probe's free area, in screen pixels.
    pad: Rect,
    failures: Vec<String>,
}

impl Session {
    /// Runs one named check, printing PASS or FAIL with its duration.
    fn step(&mut self, name: &str, work: impl FnOnce(&mut Self) -> Outcome) -> bool {
        let started = Instant::now();
        let outcome = work(self);
        let elapsed = started.elapsed().as_secs_f64() * 1000.0;
        match outcome {
            Ok(detail) => {
                println!("PASS {name} ({elapsed:.0} ms) {detail}");
                true
            }
            Err(reason) => {
                println!("FAIL {name} ({elapsed:.0} ms): {reason}");
                self.failures.push(name.to_owned());
                false
            }
        }
    }

    fn in_pad(&self, dx: f64, dy: f64) -> Point {
        Point {
            x: self.pad.x + dx,
            y: self.pad.y + dy,
        }
    }
}

/// The probe's event log.
struct Log(PathBuf);

impl Log {
    fn text(&self) -> String {
        std::fs::read_to_string(&self.0).unwrap_or_default()
    }

    fn mark(&self) -> usize {
        self.text().len()
    }

    /// The first line after `since` containing `needle`, waiting up to 3 s for it.
    fn wait(&self, since: usize, needle: &str) -> Outcome {
        let deadline = Instant::now() + Duration::from_secs(3);
        loop {
            let text = self.text();
            let new = text.get(since..).unwrap_or("");
            if let Some(line) = new.lines().find(|line| line.contains(needle)) {
                return Ok(line.to_owned());
            }
            if Instant::now() >= deadline {
                return Err(format!(
                    "the probe never logged `{needle}`; it logged {new:?}"
                ));
            }
            thread::sleep(Duration::from_millis(20));
        }
    }
}

fn fail(error: PlatformError) -> String {
    format!("{error:?}")
}

fn node<'a>(nodes: &'a [UiNode], role: &str, name: Option<&str>) -> Option<&'a UiNode> {
    nodes.iter().find(|node| {
        node.role == role && name.is_none_or(|name| node.name.as_deref() == Some(name))
    })
}

#[test]
#[ignore = "drives the real mouse and keyboard; see the module docs"]
fn smoke_desktop_against_probe() {
    let folder = std::env::current_exe()
        .unwrap()
        .parent()
        .unwrap()
        .to_path_buf();
    let log = Log(folder.join("probe.log"));
    let _ = std::fs::remove_file(&log.0);
    let mut desktop = WindowsDesktop::new();
    let system = desktop.system();
    println!("INFO system: {} on {}", system.os, system.machine);
    let started = Instant::now();
    let request = LaunchRequest {
        app: folder.join("probe_app_windows.exe").display().to_string(),
        arguments: vec![log.0.display().to_string()],
    };
    let pid = desktop.launch(&request).expect("the probe starts");
    let ready = log.wait(0, "ready").expect("the probe opens its window");
    println!(
        "PASS launch ({:.0} ms) pid {pid}: {ready}",
        started.elapsed().as_secs_f64() * 1000.0
    );
    let field = |name: &str| {
        let value = ready
            .split_whitespace()
            .find_map(|part| part.strip_prefix(name));
        value.unwrap().to_owned()
    };
    let pad: Vec<f64> = field("pad=")
        .split(',')
        .map(|value| value.parse().unwrap())
        .collect();
    let mut session = Session {
        desktop,
        folder,
        log,
        pid,
        window: field("hwnd=").parse().unwrap(),
        pad: Rect {
            x: pad[0],
            y: pad[1],
            width: pad[2] - pad[0],
            height: pad[3] - pad[1],
        },
        failures: Vec::new(),
    };

    screen::check(&mut session);
    let tree = interface::check(&mut session);
    input::check(&mut session, &tree);
    finish(&mut session);
    assert!(
        session.failures.is_empty(),
        "failed: {:?}",
        session.failures
    );
}

fn finish(session: &mut Session) {
    session.step("launch a missing program", |session| {
        let request = LaunchRequest {
            app: r"C:\cm-hostctl-missing\nothing.exe".into(),
            arguments: Vec::new(),
        };
        match session.desktop.launch(&request) {
            Err(PlatformError::NotFound(what)) => Ok(what),
            other => Err(format!("{other:?}")),
        }
    });
    session.step("launch an unknown Store app", |session| {
        let request = LaunchRequest {
            app: "CmHostctl.Missing_0000000000000!App".into(),
            arguments: Vec::new(),
        };
        match session.desktop.launch(&request) {
            Err(PlatformError::Failed(message)) => Ok(message),
            other => Err(format!("{other:?}")),
        }
    });
    let closed = session.step("quit", |session| {
        let mark = session.log.mark();
        let target = AppTarget::Pid(session.pid);
        session.desktop.quit(&target, false).map_err(fail)?;
        session.log.wait(mark, "exit")?;
        thread::sleep(Duration::from_millis(300));
        let windows = session.desktop.windows().map_err(fail)?;
        let pid = session.pid;
        (!windows.iter().any(|info| info.pid == pid))
            .then(String::new)
            .ok_or("still listed".to_owned())
    });
    if !closed {
        let pid = session.pid;
        let _ = session.desktop.quit(&AppTarget::Pid(pid), true);
    }
}
