//! Starting and quitting. The window stays hidden until the interface has painted, so it
//! never flashes empty; a launch by the login item may then stay in the background instead
//! (`dock`). Quitting is the interface's decision: its quit dialog may ask whether running
//! accounts keep going, and then calls back with the choice.

use std::ffi::OsStr;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

use cm_proto::ApiError;
use serde::Serialize;
use tauri::{AppHandle, Emitter, Manager, RunEvent, Runtime};

use crate::link::DaemonLink;
use crate::{dock, leaving, window};

pub(crate) const QUIT_EVENT: &str = "cm://quit";
/// A page that hasn't painted by then is shown anyway: a visible error beats an invisible app.
const FIRST_PAINT_TIMEOUT: Duration = Duration::from_secs(5);
/// `--login-item`: the login item started this run (macOS; the LaunchAgent passes it).
pub(crate) const LOGIN_ITEM_FLAG: &str = "--login-item";

#[derive(Debug)]
pub(crate) struct Lifecycle {
    has_painted: AtomicBool,
    /// The window first showed, or the launch settled in the background; once.
    has_settled: AtomicBool,
    /// The person asked for the window while a background login launch had not settled.
    is_reveal_pending: AtomicBool,
    is_login_launch: bool,
    /// The background service opened the app only for a small window of its own: the main
    /// window stays away (`leaving`).
    is_background_launch: bool,
    /// The main window has shown.
    has_shown: AtomicBool,
    /// A development self-test uses the window without ever showing it.
    stays_hidden: bool,
    /// Asks for attention when it first shows behind whatever is in front: a linked window the
    /// person may be waiting for.
    asks_for_attention: bool,
}

impl Lifecycle {
    pub(crate) fn new(stays_hidden: bool, is_login_launch: bool) -> Self {
        Self {
            has_painted: AtomicBool::new(false),
            has_settled: AtomicBool::new(false),
            is_reveal_pending: AtomicBool::new(false),
            is_login_launch,
            is_background_launch: false,
            has_shown: AtomicBool::new(false),
            stays_hidden,
            asks_for_attention: false,
        }
    }

    pub(crate) fn opened_in_background(self, is_background_launch: bool) -> Self {
        Self {
            is_background_launch,
            ..self
        }
    }

    pub(crate) fn linked() -> Self {
        Self {
            asks_for_attention: true,
            ..Self::new(false, false)
        }
    }

    fn has_painted(&self) -> bool {
        self.has_painted.load(Ordering::SeqCst)
    }
}

/// Whether `args` say the login item started this run. Only macOS passes the flag.
pub(crate) fn is_login_launch<S: AsRef<OsStr>>(args: impl IntoIterator<Item = S>) -> bool {
    cfg!(target_os = "macos")
        && args
            .into_iter()
            .any(|arg| arg.as_ref() == OsStr::new(LOGIN_ITEM_FLAG))
}

/// Whether `args` say that the background service opened this run out of the way
/// (`cm_platform::AppLaunch::InBackground`).
pub(crate) fn is_background_launch<S: AsRef<OsStr>>(args: impl IntoIterator<Item = S>) -> bool {
    args.into_iter()
        .any(|arg| arg.as_ref() == OsStr::new(cm_platform::IN_BACKGROUND_FLAG))
}

/// The main window shows: from now on this is an app the person uses.
pub(crate) fn shown<R: Runtime>(app: &AppHandle<R>) {
    if let Some(lifecycle) = app.try_state::<Lifecycle>() {
        lifecycle.has_shown.store(true, Ordering::SeqCst);
    }
    #[cfg(target_os = "macos")]
    crate::on_top::quiet::let_go();
}

pub(crate) fn has_shown<R: Runtime>(app: &AppHandle<R>) -> bool {
    app.state::<Lifecycle>().has_shown.load(Ordering::SeqCst)
}

/// Payload of the `cm://quit` event.
#[derive(Debug, Clone, Copy, Serialize)]
#[serde(rename_all = "camelCase")]
struct QuitRequest {
    stop_all: bool,
}

/// The interface painted its first frame.
pub(crate) fn painted<R: Runtime>(app: &AppHandle<R>) {
    let lifecycle = app.state::<Lifecycle>();
    if !lifecycle.has_painted.swap(true, Ordering::SeqCst) && !lifecycle.stays_hidden {
        settle(app);
    }
}

/// Whether the main window's page has painted, and so listens to the shell's events.
pub(crate) fn has_painted<R: Runtime>(app: &AppHandle<R>) -> bool {
    app.state::<Lifecycle>().has_painted()
}

pub(crate) fn reveal_without_first_paint<R: Runtime>(app: &AppHandle<R>) {
    if app.state::<Lifecycle>().stays_hidden {
        return;
    }
    let app = app.clone();
    tauri::async_runtime::spawn(async move {
        tokio::time::sleep(FIRST_PAINT_TIMEOUT).await;
        if !has_painted(&app) {
            tracing::warn!("the interface did not report its first paint; showing the window");
            settle(&app);
        }
    });
}

/// The window's first show, once: in front if the person already asked for it, else shown
/// without focus, unless the launch stays in the background.
fn settle<R: Runtime>(app: &AppHandle<R>) {
    let lifecycle = app.state::<Lifecycle>();
    if lifecycle.has_settled.swap(true, Ordering::SeqCst) {
        return;
    }
    if lifecycle.is_reveal_pending.swap(false, Ordering::SeqCst) {
        window::reveal_now(app);
    } else if lifecycle.is_background_launch {
        dock::stay_in_background(app);
        leaving::once_done(app);
    } else if dock::starts_in_background(app, lifecycle.is_login_launch) {
        dock::stay_in_background(app);
    } else {
        window::show(app);
        if lifecycle.asks_for_attention {
            window::ask_for_attention(app);
        }
    }
}

/// Brings the window to the front, once its page has painted.
pub(crate) fn reveal_when_painted<R: Runtime>(app: &AppHandle<R>) {
    let lifecycle = app.state::<Lifecycle>();
    lifecycle.is_reveal_pending.store(true, Ordering::SeqCst);
    // Settled already: the request is ours unless the settling took it meanwhile.
    if lifecycle.has_settled.load(Ordering::SeqCst)
        && lifecycle.is_reveal_pending.swap(false, Ordering::SeqCst)
    {
        window::reveal_now(app);
    }
}

/// Whether a reveal waits for the first paint: only while a launch that will stay in the
/// background has not settled, so the window never comes up empty. The settling reveals it.
pub(crate) fn holds_reveal<R: Runtime>(app: &AppHandle<R>) -> bool {
    let Some(lifecycle) = app.try_state::<Lifecycle>() else {
        return false;
    };
    let stays_in_background = lifecycle.is_background_launch
        || dock::starts_in_background(app, lifecycle.is_login_launch);
    if lifecycle.has_settled.load(Ordering::SeqCst) || !stays_in_background {
        return false;
    }
    lifecycle.is_reveal_pending.store(true, Ordering::SeqCst);
    // Settled meanwhile: the request is ours again unless the settling took it.
    !lifecycle.has_settled.load(Ordering::SeqCst)
        || !lifecycle.is_reveal_pending.swap(false, Ordering::SeqCst)
}

/// ⌘Q, ⌥⌘Q, or Quit in the menu bar extra. Without a working page, quits at once and
/// leaves the accounts running, which is what "keep running" does.
pub(crate) fn request_quit<R: Runtime>(app: &AppHandle<R>, stop_all: bool) {
    if has_painted(app) {
        match app.emit_to(window::MAIN, QUIT_EVENT, QuitRequest { stop_all }) {
            Ok(()) => return,
            Err(error) => tracing::warn!(%error, "could not ask the window about quitting"),
        }
    }
    let app = app.clone();
    tauri::async_runtime::spawn(async move {
        if let Err(error) = quit(&app, stop_all).await {
            tracing::warn!(code = %error.code, error = %error.message, "quitting without stopping the accounts");
            app.exit(0);
        }
    });
}

/// Ends the app. With `stop_all`, the daemon stops every account and exits first; the
/// window shows that progress from the account events it receives meanwhile.
pub(crate) async fn quit<R: Runtime>(app: &AppHandle<R>, stop_all: bool) -> Result<(), ApiError> {
    if stop_all {
        let link = app.state::<DaemonLink>().inner().clone();
        link.stop_daemon().await?;
        if !link.is_remote() {
            tracing::info!("the background service stopped; quitting");
        }
    }
    app.exit(0);
    Ok(())
}

pub(crate) fn on_run_event<R: Runtime>(app: &AppHandle<R>, event: &RunEvent) {
    match event {
        // A click on the Dock icon.
        #[cfg(target_os = "macos")]
        RunEvent::Reopen { .. } => window::reveal(app),
        // The last window went away without the app deciding to quit; it never closes on
        // its own (closing hides it), so treat this like ⌘Q.
        RunEvent::ExitRequested {
            code: None, api, ..
        } => {
            api.prevent_exit();
            request_quit(app, false);
        }
        _ => {}
    }
}

/// Opts out of quick termination. With sudden or automatic termination, macOS also ends the
/// processes the app started (the daemon and its VM helpers, so Linux would be cut off
/// instead of shutting down), while quitting the app must leave the accounts running.
#[cfg(target_os = "macos")]
pub(crate) fn keep_daemon_on_quit() {
    let process = objc2_foundation::NSProcessInfo::processInfo();
    process.disableSuddenTermination();
    process.disableAutomaticTermination(&objc2_foundation::NSString::from_str(
        "accounts keep running in the background",
    ));
}

#[cfg(not(target_os = "macos"))]
pub(crate) fn keep_daemon_on_quit() {}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_background_service_opens_the_app_out_of_the_way_by_its_flag_alone() {
        assert!(is_background_launch(["claude-manager", "--in-background"]));
        for args in [&["claude-manager"][..], &["claude-manager", "--in-back"]] {
            assert!(!is_background_launch(args), "{args:?}");
        }
    }

    #[test]
    fn only_the_login_item_flag_marks_a_login_launch_and_only_on_a_mac() {
        let login = is_login_launch(["claude-manager", LOGIN_ITEM_FLAG]);
        assert_eq!(login, cfg!(target_os = "macos"));
        assert!(!is_login_launch(["claude-manager"]));
        assert!(!is_login_launch(["claude-manager", "--login-items"]));
        assert!(!is_login_launch(["claude-manager", "-psn_0_1"]));
    }
}
