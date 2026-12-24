//! Starting and quitting. The window stays hidden until the interface has painted, so it
//! never flashes empty; a launch by the login item may then stay in the background instead
//! (`dock`). Quitting is the interface's decision: its quit dialog may ask whether running
//! accounts keep going, and then calls back with the choice. An interface that does not even
//! say that it heard is stuck, and the app quits without it.

use std::ffi::OsStr;
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use std::time::Duration;

use cm_proto::ApiError;
use serde::Serialize;
use tauri::{AppHandle, Emitter, Manager, RunEvent, Runtime};
use tokio::sync::watch;

use crate::link::DaemonLink;
use crate::{dock, leaving, window};

pub(crate) const QUIT_EVENT: &str = "cm://quit";
/// A page that hasn't painted by then is shown anyway: a visible error beats an invisible app.
const FIRST_PAINT_TIMEOUT: Duration = Duration::from_secs(5);
/// A page that has not said by then that it heard a request to quit is stuck.
const HEARD_WAIT: Duration = Duration::from_secs(3);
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
    /// The number of the last request to quit.
    last_quit: AtomicU32,
    /// The last of those requests the page said it heard.
    heard_quit: watch::Sender<u32>,
}

/// A request to quit, on its way to the page.
struct Asked {
    number: u32,
    heard: watch::Receiver<u32>,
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
            last_quit: AtomicU32::new(0),
            heard_quit: watch::Sender::new(0),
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

    /// The next request to quit.
    fn ask_to_quit(&self) -> Asked {
        Asked {
            number: self.last_quit.fetch_add(1, Ordering::SeqCst) + 1,
            heard: self.heard_quit.subscribe(),
        }
    }

    fn quit_heard(&self, number: u32) {
        self.heard_quit
            .send_modify(|heard| *heard = (*heard).max(number));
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
    /// Tells it from the others; the page says it back.
    number: u32,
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

/// ⌘Q, ⌥⌘Q, or Quit in the menu bar extra. Without a working page, quits by itself and leaves
/// the accounts running, which is what "keep running" does: at once when the page never painted,
/// and after [`HEARD_WAIT`] when it does not say that it heard.
pub(crate) fn request_quit<R: Runtime>(app: &AppHandle<R>, stop_all: bool) {
    let asked = ask_page(app, stop_all);
    let app = app.clone();
    let directly = async move {
        if let Err(error) = quit(&app, stop_all).await {
            tracing::warn!(code = %error.code, error = %error.message, "quitting without stopping the accounts");
            app.exit(0);
        }
    };
    tauri::async_runtime::spawn(async move {
        match asked {
            Some(asked) => unless_heard(asked, directly).await,
            None => directly.await,
        }
    });
}

/// Hands the page the next request to quit; `None` when there is no page to ask.
fn ask_page<R: Runtime>(app: &AppHandle<R>, stop_all: bool) -> Option<Asked> {
    if !has_painted(app) {
        return None;
    }
    let asked = app.state::<Lifecycle>().ask_to_quit();
    let request = QuitRequest {
        number: asked.number,
        stop_all,
    };
    match app.emit_to(window::MAIN, QUIT_EVENT, request) {
        Ok(()) => Some(asked),
        Err(error) => {
            tracing::warn!(%error, "could not ask the window about quitting");
            None
        }
    }
}

/// Quits with `directly` unless the page says in time that it heard `asked`, or a later request:
/// from then on quitting is between the page and the person, however long they think about it.
async fn unless_heard(mut asked: Asked, directly: impl Future<Output = ()>) {
    let heard = asked.heard.wait_for(|heard| *heard >= asked.number);
    let is_heard = tokio::time::timeout(HEARD_WAIT, heard)
        .await
        .is_ok_and(|heard| heard.is_ok());
    if is_heard {
        return;
    }
    tracing::warn!("the interface does not answer; quitting without it");
    directly.await;
}

/// The page got the request to quit `number`, and sees to it from here.
pub(crate) fn quit_heard<R: Runtime>(app: &AppHandle<R>, number: u32) {
    app.state::<Lifecycle>().quit_heard(number);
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
    use std::sync::{Arc, Mutex, mpsc};

    use serde_json::{Value, json};
    use tauri::Listener;
    use tauri::ipc::{CallbackFn, InvokeBody};
    use tauri::test::{INVOKE_KEY, MockRuntime, get_ipc_response, mock_builder};
    use tauri::webview::InvokeRequest;
    use tokio::time::Instant;

    use super::*;
    use crate::commands;

    /// An app that notes when it quits without its page.
    struct App {
        lifecycle: Lifecycle,
        began: Instant,
        quits: Arc<Mutex<Vec<(u32, Duration)>>>,
    }

    impl App {
        fn new() -> Self {
            Self {
                lifecycle: Lifecycle::new(false, false),
                began: Instant::now(),
                quits: Arc::default(),
            }
        }

        /// ⌘Q: the number of the request.
        fn ask(&self) -> u32 {
            let asked = self.lifecycle.ask_to_quit();
            let (number, began) = (asked.number, self.began);
            let quits = Arc::clone(&self.quits);
            let directly = async move { quits.lock().unwrap().push((number, began.elapsed())) };
            tokio::spawn(unless_heard(asked, directly));
            number
        }

        /// The requests it quit for by itself.
        fn quits(&self) -> Vec<u32> {
            let quits = self.quits.lock().unwrap();
            quits.iter().map(|(number, _)| *number).collect()
        }
    }

    async fn after(millis: u64) {
        tokio::time::sleep(Duration::from_millis(millis)).await;
    }

    #[tokio::test(start_paused = true)]
    async fn quits_by_itself_within_seconds_when_the_page_says_nothing() {
        let app = App::new();
        let request = app.ask();
        after(2_900).await;
        assert!(app.quits().is_empty(), "the page may only be busy");
        after(3_600_000).await;
        assert_eq!(app.quits(), [request], "once");
        let (_, took) = app.quits.lock().unwrap()[0];
        assert!(took < Duration::from_millis(3_100), "{took:?}");
    }

    #[tokio::test(start_paused = true)]
    async fn never_quits_by_itself_while_the_page_asks_however_long_the_person_thinks() {
        // Whether the page says so at once, or only just in time.
        for heard_after in [0, 2_900] {
            let app = App::new();
            let request = app.ask();
            after(heard_after).await;
            app.lifecycle.quit_heard(request);
            after(60_000).await;
            assert!(app.quits().is_empty(), "a minute, {heard_after}");
            // Asked again while the question is up.
            let again = app.ask();
            app.lifecycle.quit_heard(again);
            after(3_600_000).await;
            assert!(app.quits().is_empty(), "an hour, {heard_after}");
        }
    }

    #[tokio::test(start_paused = true)]
    async fn a_request_that_went_unheard_does_not_end_the_question_of_a_later_one() {
        let app = App::new();
        app.ask();
        after(2_000).await;
        let second = app.ask();
        app.lifecycle.quit_heard(second);
        after(60_000).await;
        assert!(app.quits().is_empty());
    }

    #[tokio::test(start_paused = true)]
    async fn a_page_stuck_since_it_last_heard_is_not_waited_for() {
        let app = App::new();
        let first = app.ask();
        app.lifecycle.quit_heard(first);
        after(60_000).await;
        let second = app.ask();
        // Said late, or once more: it is still about the first.
        app.lifecycle.quit_heard(first);
        after(2_900).await;
        assert!(app.quits().is_empty());
        after(200).await;
        assert_eq!(app.quits(), [second]);
    }

    #[tokio::test(start_paused = true)]
    async fn a_request_nobody_can_hear_any_more_is_not_waited_for() {
        let app = App::new();
        let request = app.ask();
        let quits = Arc::clone(&app.quits);
        drop(app);
        after(1).await;
        let quits = quits.lock().unwrap();
        assert!(matches!(&quits[..], [(number, _)] if *number == request));
    }

    /// From the request to the page's word that it heard it, through the app's own permissions:
    /// one that is refused has the app quit under the page's question.
    #[test]
    fn the_page_is_asked_by_number_and_may_say_that_it_heard() {
        let app = mock_builder()
            .manage(Lifecycle::new(true, false))
            .invoke_handler(tauri::generate_handler![commands::app::app_quit_heard])
            .build(tauri::generate_context!(test = true))
            .unwrap();
        let window = |label: &str| {
            tauri::WebviewWindowBuilder::new(&app, label, Default::default())
                .build()
                .unwrap()
        };
        let (main, desktop) = (window("main"), window("desktop-7"));
        let (tell, told) = mpsc::channel();
        app.listen_any(QUIT_EVENT, move |event| {
            tell.send(event.payload().to_owned()).unwrap();
        });
        let handle = app.handle();
        assert!(ask_page(handle, false).is_none(), "it never painted");
        painted(handle);
        let first = ask_page(handle, false).unwrap();
        let second = ask_page(handle, true).unwrap();
        let requests: Vec<Value> = told
            .try_iter()
            .map(|payload| serde_json::from_str(&payload).unwrap())
            .collect();
        assert_eq!(
            requests,
            [
                json!({"number": 1, "stopAll": false}),
                json!({"number": 2, "stopAll": true}),
            ]
        );

        let hears = |window: &tauri::WebviewWindow<MockRuntime>, number: u32| {
            get_ipc_response(
                window,
                InvokeRequest {
                    cmd: "app_quit_heard".to_owned(),
                    callback: CallbackFn(0),
                    error: CallbackFn(1),
                    url: window.url().unwrap(),
                    body: InvokeBody::Json(json!({ "number": number })),
                    headers: Default::default(),
                    invoke_key: INVOKE_KEY.to_owned(),
                },
            )
        };
        assert!(hears(&desktop, 2).is_err());
        assert_eq!(*first.heard.borrow(), 0);
        assert!(hears(&main, first.number).is_ok());
        assert_eq!(*second.heard.borrow(), 1);
        assert!(hears(&main, second.number).is_ok());
        assert_eq!(*second.heard.borrow(), 2);
    }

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
