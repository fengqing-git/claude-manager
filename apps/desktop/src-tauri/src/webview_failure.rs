//! Listens for WebView2's `ProcessFailed`, which neither wry nor Tauri handle: a page whose
//! process crashed was left on WebView2's error page with nothing in the log. Every failure
//! is logged with the kind of process, the reason, the exit code and the window. When the main
//! window's page process exits, the page is reloaded as the error page's Refresh would, a few
//! times at most; the notice window goes with its page, and comes back in a while. Anything else
//! is only logged: WebView2 restarts its GPU and utility processes itself, a frame's error page
//! stays in the frame, the pages of other windows may not reload (a plugin's page loads once,
//! with its ticket), and a browser process that exits takes the whole webview with it.

use std::collections::VecDeque;
use std::time::{Duration, Instant};

/// Reloads within [`RELOAD_PERIOD`] before a page that keeps crashing is left on the error
/// page, whose Refresh still works.
const RELOADS: usize = 3;
const RELOAD_PERIOD: Duration = Duration::from_secs(10 * 60);

/// The recent automatic reloads of one webview's page.
#[derive(Debug, Default)]
struct Reloads(VecDeque<Instant>);

impl Reloads {
    /// Whether another reload is allowed now; one that is counts.
    fn take(&mut self, now: Instant) -> bool {
        while self
            .0
            .front()
            .is_some_and(|reloaded| now.saturating_duration_since(*reloaded) >= RELOAD_PERIOD)
        {
            self.0.pop_front();
        }
        if self.0.len() >= RELOADS {
            return false;
        }
        self.0.push_back(now);
        true
    }
}

/// Both ways to read a process exit code: Windows' own failures (`0xc0000005` is an access
/// violation) are only recognizable in hexadecimal.
fn exit_code(code: i32) -> String {
    format!("{code} ({code:#010x})")
}

/// The file name of the module a failure came from: its folder may name the Windows user.
fn file_name(path: &str) -> Option<&str> {
    path.rsplit(['\\', '/'])
        .next()
        .filter(|name| !name.is_empty())
}

#[cfg(windows)]
pub(crate) use self::windows::plugin;

#[cfg(windows)]
// WebView2 is a COM API: every call is `unsafe`, on interfaces the webview hands over.
#[allow(unsafe_code)]
mod windows {
    use std::time::Instant;

    use tauri::plugin::{Builder, TauriPlugin};
    use tauri::{AppHandle, Manager, Webview, Wry};
    use webview2_com::Microsoft::Web::WebView2::Win32::{
        COREWEBVIEW2_PROCESS_FAILED_KIND, COREWEBVIEW2_PROCESS_FAILED_KIND_BROWSER_PROCESS_EXITED,
        COREWEBVIEW2_PROCESS_FAILED_KIND_FRAME_RENDER_PROCESS_EXITED,
        COREWEBVIEW2_PROCESS_FAILED_KIND_GPU_PROCESS_EXITED,
        COREWEBVIEW2_PROCESS_FAILED_KIND_PPAPI_BROKER_PROCESS_EXITED,
        COREWEBVIEW2_PROCESS_FAILED_KIND_PPAPI_PLUGIN_PROCESS_EXITED,
        COREWEBVIEW2_PROCESS_FAILED_KIND_RENDER_PROCESS_EXITED,
        COREWEBVIEW2_PROCESS_FAILED_KIND_RENDER_PROCESS_UNRESPONSIVE,
        COREWEBVIEW2_PROCESS_FAILED_KIND_SANDBOX_HELPER_PROCESS_EXITED,
        COREWEBVIEW2_PROCESS_FAILED_KIND_UNKNOWN_PROCESS_EXITED,
        COREWEBVIEW2_PROCESS_FAILED_KIND_UTILITY_PROCESS_EXITED,
        COREWEBVIEW2_PROCESS_FAILED_REASON, COREWEBVIEW2_PROCESS_FAILED_REASON_CRASHED,
        COREWEBVIEW2_PROCESS_FAILED_REASON_LAUNCH_FAILED,
        COREWEBVIEW2_PROCESS_FAILED_REASON_OUT_OF_MEMORY,
        COREWEBVIEW2_PROCESS_FAILED_REASON_PROFILE_DELETED,
        COREWEBVIEW2_PROCESS_FAILED_REASON_TERMINATED,
        COREWEBVIEW2_PROCESS_FAILED_REASON_UNEXPECTED,
        COREWEBVIEW2_PROCESS_FAILED_REASON_UNRESPONSIVE, ICoreWebView2, ICoreWebView2Controller,
        ICoreWebView2ProcessFailedEventArgs, ICoreWebView2ProcessFailedEventArgs2,
        ICoreWebView2ProcessFailedEventArgs3,
    };
    use webview2_com::{ProcessFailedEventHandler, take_pwstr};
    use windows::core::{Interface, PWSTR, Result};

    use super::{Reloads, exit_code, file_name};
    use crate::{navigation, notice_window};

    /// Watches every webview the app makes, from the moment it exists.
    pub(crate) fn plugin() -> TauriPlugin<Wry> {
        Builder::new("webview-failure")
            .on_webview_ready(|webview| watch(&webview))
            .build()
    }

    fn watch(webview: &Webview<Wry>) {
        let label = webview.label().to_owned();
        let app = webview.app_handle().clone();
        let scheduled = webview.with_webview(move |platform| {
            // SAFETY: the controller belongs to this live webview, on its own thread.
            if let Err(error) = unsafe { listen(&platform.controller(), app, label.clone()) } {
                tracing::warn!(%error, window = %label, "could not watch the webview's processes");
            }
        });
        if let Err(error) = scheduled {
            tracing::warn!(%error, "could not reach the webview to watch its processes");
        }
    }

    unsafe fn listen(
        controller: &ICoreWebView2Controller,
        app: AppHandle<Wry>,
        window: String,
    ) -> Result<()> {
        unsafe {
            let webview = controller.CoreWebView2()?;
            let mut reloads = Reloads::default();
            let handler = ProcessFailedEventHandler::create(Box::new(move |sender, args| {
                if let Some(args) = args {
                    failed(&app, &window, sender.as_ref(), &args, &mut reloads);
                }
                Ok(())
            }));
            let mut token = 0_i64;
            webview.add_ProcessFailed(&handler, &mut token)
        }
    }

    /// What WebView2 says about a failed process; older runtimes give only its kind.
    struct Failure {
        kind: COREWEBVIEW2_PROCESS_FAILED_KIND,
        reason: Option<COREWEBVIEW2_PROCESS_FAILED_REASON>,
        exit_code: Option<i32>,
        /// WebView2's name for the process, such as "Audio Service"; empty for most.
        description: String,
        module: String,
    }

    fn failed(
        app: &AppHandle<Wry>,
        window: &str,
        webview: Option<&ICoreWebView2>,
        args: &ICoreWebView2ProcessFailedEventArgs,
        reloads: &mut Reloads,
    ) {
        let failure = match read(args) {
            Ok(failure) => failure,
            Err(error) => {
                tracing::warn!(%error, window, "a webview process failed, and WebView2 did not say which");
                return;
            }
        };
        if notice_window::is_notice(window)
            && [
                COREWEBVIEW2_PROCESS_FAILED_KIND_RENDER_PROCESS_EXITED,
                COREWEBVIEW2_PROCESS_FAILED_KIND_BROWSER_PROCESS_EXITED,
            ]
            .contains(&failure.kind)
        {
            notice_window::page_lost(app);
        }
        let kind = kind_name(failure.kind);
        let reason = failure.reason.map_or("not reported", reason_name);
        let code = failure
            .exit_code
            .map_or_else(|| "not reported".to_owned(), exit_code);
        let (process, module) = (failure.description.as_str(), failure.module.as_str());
        if failure.kind == COREWEBVIEW2_PROCESS_FAILED_KIND_BROWSER_PROCESS_EXITED {
            tracing::error!(window, kind, reason, exit_code = %code, process, module, "a webview's browser process exited: the window stays blank until Claude Manager restarts");
            return;
        }
        tracing::warn!(window, kind, reason, exit_code = %code, process, module, "a webview process failed");
        if failure.kind != COREWEBVIEW2_PROCESS_FAILED_KIND_RENDER_PROCESS_EXITED
            || !navigation::is_app_window(window)
        {
            return;
        }
        let Some(webview) = webview else {
            return;
        };
        if !reloads.take(Instant::now()) {
            tracing::warn!(
                window,
                "left the page on WebView2's error page: it was reloaded after crashing too often"
            );
            return;
        }
        // SAFETY: the webview raised this event on its own thread and is still alive.
        match unsafe { webview.Reload() } {
            Ok(()) => tracing::info!(window, "reloaded the page after its process exited"),
            Err(error) => {
                tracing::warn!(%error, window, "could not reload the page after its process exited")
            }
        }
    }

    fn read(args: &ICoreWebView2ProcessFailedEventArgs) -> Result<Failure> {
        let mut kind = COREWEBVIEW2_PROCESS_FAILED_KIND::default();
        // SAFETY: the arguments are alive for the length of the event.
        unsafe { args.ProcessFailedKind(&mut kind)? };
        let mut failure = Failure {
            kind,
            reason: None,
            exit_code: None,
            description: String::new(),
            module: String::new(),
        };
        if let Ok(details) = args.cast::<ICoreWebView2ProcessFailedEventArgs2>() {
            let mut reason = COREWEBVIEW2_PROCESS_FAILED_REASON::default();
            let mut code = 0_i32;
            let mut description = PWSTR::null();
            // SAFETY: as above; the description is the caller's to free, which `take_pwstr` does.
            unsafe {
                failure.reason = details.Reason(&mut reason).ok().map(|()| reason);
                failure.exit_code = details.ExitCode(&mut code).ok().map(|()| code);
                if details.ProcessDescription(&mut description).is_ok() {
                    failure.description = take_pwstr(description);
                }
            }
        }
        if let Ok(details) = args.cast::<ICoreWebView2ProcessFailedEventArgs3>() {
            let mut path = PWSTR::null();
            // SAFETY: as above.
            if unsafe { details.FailureSourceModulePath(&mut path) }.is_ok() {
                let path = take_pwstr(path);
                failure.module = file_name(&path).unwrap_or_default().to_owned();
            }
        }
        Ok(failure)
    }

    fn kind_name(kind: COREWEBVIEW2_PROCESS_FAILED_KIND) -> &'static str {
        match kind {
            COREWEBVIEW2_PROCESS_FAILED_KIND_BROWSER_PROCESS_EXITED => "browser_process_exited",
            COREWEBVIEW2_PROCESS_FAILED_KIND_RENDER_PROCESS_EXITED => "render_process_exited",
            COREWEBVIEW2_PROCESS_FAILED_KIND_RENDER_PROCESS_UNRESPONSIVE => {
                "render_process_unresponsive"
            }
            COREWEBVIEW2_PROCESS_FAILED_KIND_FRAME_RENDER_PROCESS_EXITED => {
                "frame_render_process_exited"
            }
            COREWEBVIEW2_PROCESS_FAILED_KIND_UTILITY_PROCESS_EXITED => "utility_process_exited",
            COREWEBVIEW2_PROCESS_FAILED_KIND_SANDBOX_HELPER_PROCESS_EXITED => {
                "sandbox_helper_process_exited"
            }
            COREWEBVIEW2_PROCESS_FAILED_KIND_GPU_PROCESS_EXITED => "gpu_process_exited",
            COREWEBVIEW2_PROCESS_FAILED_KIND_PPAPI_PLUGIN_PROCESS_EXITED => {
                "ppapi_plugin_process_exited"
            }
            COREWEBVIEW2_PROCESS_FAILED_KIND_PPAPI_BROKER_PROCESS_EXITED => {
                "ppapi_broker_process_exited"
            }
            COREWEBVIEW2_PROCESS_FAILED_KIND_UNKNOWN_PROCESS_EXITED => "unknown_process_exited",
            _ => "unrecognized",
        }
    }

    fn reason_name(reason: COREWEBVIEW2_PROCESS_FAILED_REASON) -> &'static str {
        match reason {
            COREWEBVIEW2_PROCESS_FAILED_REASON_UNEXPECTED => "unexpected",
            COREWEBVIEW2_PROCESS_FAILED_REASON_UNRESPONSIVE => "unresponsive",
            COREWEBVIEW2_PROCESS_FAILED_REASON_TERMINATED => "terminated",
            COREWEBVIEW2_PROCESS_FAILED_REASON_CRASHED => "crashed",
            COREWEBVIEW2_PROCESS_FAILED_REASON_LAUNCH_FAILED => "launch_failed",
            COREWEBVIEW2_PROCESS_FAILED_REASON_OUT_OF_MEMORY => "out_of_memory",
            COREWEBVIEW2_PROCESS_FAILED_REASON_PROFILE_DELETED => "profile_deleted",
            _ => "unrecognized",
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_page_that_keeps_crashing_stops_being_reloaded() {
        let start = Instant::now();
        let mut reloads = Reloads::default();
        for seconds in [0, 10, 20] {
            assert!(
                reloads.take(start + Duration::from_secs(seconds)),
                "{seconds}"
            );
        }
        assert!(!reloads.take(start + Duration::from_secs(30)));
        assert!(!reloads.take(start + RELOAD_PERIOD - Duration::from_secs(1)));
    }

    #[test]
    fn reloads_are_allowed_again_once_earlier_ones_are_old_enough() {
        let start = Instant::now();
        let mut reloads = Reloads::default();
        for seconds in [0, 60, 120] {
            assert!(reloads.take(start + Duration::from_secs(seconds)));
        }
        // Only the first has aged out, so only one more fits.
        let later = start + RELOAD_PERIOD;
        assert!(reloads.take(later));
        assert!(!reloads.take(later + Duration::from_secs(1)));
        assert!(reloads.take(later + Duration::from_secs(60)));
    }

    #[test]
    fn an_exit_code_reads_both_ways() {
        assert_eq!(exit_code(-1_073_741_819), "-1073741819 (0xc0000005)");
        assert_eq!(exit_code(-536_870_904), "-536870904 (0xe0000008)");
        assert_eq!(exit_code(1), "1 (0x00000001)");
    }

    #[test]
    fn only_the_module_file_name_is_kept() {
        assert_eq!(
            file_name(r"C:\Users\someone\AppData\Local\Vendor\hook64.dll"),
            Some("hook64.dll")
        );
        assert_eq!(file_name("msedge.dll"), Some("msedge.dll"));
        assert_eq!(file_name("C:/Program Files/x/y.dll"), Some("y.dll"));
        assert_eq!(file_name(""), None);
        assert_eq!(file_name(r"C:\Users\someone\"), None);
    }
}
