//! The notice window (`docs/desktop.md`〈通知小窗〉): a small pile of cards in the bottom right
//! corner of the screen the main window is on, for what happens while nobody looks. The daemon
//! decides what is worth a card (`cm_proto::DeskNotices`), and the app's own page `notice.html`
//! draws them. Here is the window: it is there while there are cards (`life`, `stage`), where it
//! covers nothing it should not (`place`); it comes up without the app or the keyboard coming
//! along; clicks beside the cards reach what is below; and what its page may ask for is what its
//! cards are for (`gate`).

pub(crate) mod commands;
mod desk;
mod feed;
mod gate;
mod keyboard;
mod life;
mod list;
#[cfg(target_os = "macos")]
mod mac;
mod opening;
mod place;
mod pointer;
mod sound;
mod stage;
#[cfg(windows)]
mod windows;

use std::collections::HashMap;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::{Duration, Instant};

use cm_proto::Event;
use cm_proto::method::DeskNoticeList;
use tauri::utils::config::BackgroundThrottlingPolicy;
use tauri::webview::PageLoadEvent;
use tauri::{
    AppHandle, Manager, Runtime, WebviewUrl, WebviewWindow, WebviewWindowBuilder, WindowEvent, Wry,
};
use tokio::sync::Notify;

use self::desk::{Around, Desk, Spot};
use self::life::Deed;
#[cfg(target_os = "macos")]
use self::mac as platform;
pub(crate) use self::opening::Opening;
#[cfg(target_os = "macos")]
pub(crate) use self::opening::open;
use self::stage::Step;
#[cfg(windows)]
use self::windows as platform;
use crate::link::{ConnectionState, DaemonLink, LinkEvent};
use crate::on_top::look::Look;
use crate::operated::{self, Operated};
use crate::plugin_ui::floating::FloatingWindows;
use crate::{browser_chrome, on_top, window};

const LABEL: &str = "notice";
const PAGE: &str = "notice.html";
/// How often to look whether the window is still where it belongs: the main window may have gone
/// to another screen, the Dock to another side, a plugin's floating window or the person to
/// another place.
const LOOK_EVERY: Duration = Duration::from_secs(1);

pub(crate) fn is_notice(label: &str) -> bool {
    label == LABEL
}

/// Elsewhere there is no such window.
#[cfg(not(any(target_os = "macos", windows)))]
mod platform {
    use tauri::WebviewWindow;

    use crate::on_top::geometry::{Rect, Screen};

    pub(super) fn whereabouts(_: &WebviewWindow) -> Option<Rect> {
        None
    }

    pub(super) fn page_screen(_: Option<&WebviewWindow>, screen: &Screen) -> Screen {
        *screen
    }

    pub(super) fn adopt(_: &WebviewWindow, _: Rect, _: Box<dyn Fn(bool)>) {}

    pub(super) fn show(_: &WebviewWindow, _: Rect) {}

    pub(super) fn move_to(_: &WebviewWindow, _: Rect) {}

    pub(super) fn hide(_: &WebviewWindow) {}

    pub(super) fn frame(_: &WebviewWindow) -> Option<Rect> {
        None
    }

    pub(super) fn before_close(_: Option<&WebviewWindow>) {}

    pub(super) fn shape(_: &WebviewWindow, _: &[Rect]) {}

    pub(super) fn take_clicks(_: bool) {}

    pub(super) fn take_keyboard(_: &WebviewWindow) {}

    pub(super) fn give_keyboard_back(_: &WebviewWindow) {}

    pub(super) fn keyboard_is_here(_: &WebviewWindow) -> Option<bool> {
        None
    }

    pub(super) fn is_pressed() -> bool {
        false
    }

    pub(super) fn is_away() -> bool {
        false
    }
}

/// The notice window, managed by the app, and what it goes by.
#[derive(Default)]
pub(crate) struct NoticeWindow {
    desk: Mutex<Desk>,
    /// Something changed that may have the window come, go or change.
    stirred: Notify,
}

impl NoticeWindow {
    fn desk(&self) -> MutexGuard<'_, Desk> {
        self.desk.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Changes what the window goes by, and has it looked after.
    fn stir(&self, change: impl FnOnce(&mut Desk)) {
        change(&mut self.desk());
        self.stirred.notify_one();
    }
}

/// Whether a card is on screen.
pub(crate) fn is_shown<R: Runtime>(app: &AppHandle<R>) -> bool {
    app.try_state::<NoticeWindow>()
        .is_some_and(|notices| notices.desk().is_shown())
}

/// Follows the daemon's notices from now on. Another computer's are for its own app to show. Add
/// before the link starts.
pub(crate) fn follow(app: &AppHandle<Wry>, link: &DaemonLink) {
    if link.is_remote() {
        return;
    }
    let wanted = Arc::new(Notify::new());
    tauri::async_runtime::spawn(keep_asking(app.clone(), link.clone(), Arc::clone(&wanted)));
    tauri::async_runtime::spawn(look_after(app.clone()));
    let app = app.clone();
    link.add_listener(move |event| {
        let Some(notices) = app.try_state::<NoticeWindow>() else {
            return;
        };
        match event {
            LinkEvent::Connected(_) => wanted.notify_one(),
            LinkEvent::Daemon(Event::Snapshot(snapshot)) => {
                notices.stir(|desk| desk.follow_preferences(&snapshot.preferences));
                // It may stand in for events that were dropped.
                wanted.notify_one();
            }
            LinkEvent::Daemon(Event::PrefsChanged(preferences)) => {
                notices.stir(|desk| desk.follow_preferences(preferences));
            }
            LinkEvent::Daemon(Event::DeskNoticesChanged(listed)) => {
                notices.stir(|desk| desk.take((**listed).clone()));
            }
            LinkEvent::Disconnected => notices.stir(|desk| desk.disconnected(Instant::now())),
            LinkEvent::Daemon(_) => {}
        }
    });
}

/// Asks the daemon for its notices once for each time that is `wanted`.
async fn keep_asking(app: AppHandle<Wry>, link: DaemonLink, wanted: Arc<Notify>) {
    let is_connected = || link.state() == ConnectionState::Connected;
    let notices = app.state::<NoticeWindow>();
    loop {
        wanted.notified().await;
        let question = || async {
            let listed = link.call_typed::<DeskNoticeList>(()).await?;
            if is_connected() {
                notices.stir(|desk| desk.connected(Some(listed)));
            }
            Ok(())
        };
        if let Some(error) = operated::until_answered(question, is_connected).await {
            tracing::warn!(code = %error.code, error = %error.message, "could not learn what there is to notify of");
            notices.stir(|desk| desk.connected(None));
        }
    }
}

/// Puts the window as it should be whenever something changes, and looks now and then while it
/// is there.
async fn look_after(app: AppHandle<Wry>) {
    let notices = app.state::<NoticeWindow>();
    let operated = app.state::<Operated>();
    let (mut operator, mut asking) = (operated.watch(), operated.watch_asking());
    loop {
        let needs_looks = notices.desk().needs_looks();
        let is_there = tokio::select! {
            () = notices.stirred.notified() => true,
            () = tokio::time::sleep(LOOK_EVERY), if needs_looks => true,
            changed = operator.changed() => changed.is_ok(),
            changed = asking.changed() => changed.is_ok(),
        };
        if !is_there {
            return;
        }
        let is_operated = operator.borrow().is_some();
        notices.desk().operated(is_operated);
        on_main_thread(&app, arrange);
    }
}

fn on_main_thread(app: &AppHandle<Wry>, task: impl FnOnce(&AppHandle<Wry>) + Send + 'static) {
    let handle = app.clone();
    if let Err(error) = app.run_on_main_thread(move || task(&handle)) {
        tracing::warn!(%error, "could not reach the main thread for the notice window");
    }
}

/// The page's process went, and what it drew with it: the window goes too, and comes back in a
/// while (`life`). Not at once: a webview may not go within its own event (`webview_failure`).
#[cfg(windows)]
pub(crate) fn page_lost(app: &AppHandle<Wry>) {
    let app = app.clone();
    tauri::async_runtime::spawn(async move {
        on_main_thread(&app, close);
    });
}

/// Has the window looked after, since something it keeps clear of came or went. Any thread.
pub(crate) fn make_room(app: &AppHandle<Wry>) {
    if let Some(notices) = app.try_state::<NoticeWindow>() {
        notices.stirred.notify_one();
    }
}

/// On the main thread: what there is around the window, `made` when there is one.
fn look_around(app: &AppHandle<Wry>, made: Option<&WebviewWindow>) -> Around {
    let screens = on_top::screens(app);
    let main = window::main_window(app).and_then(|main| platform::whereabouts(&main));
    let taken = app
        .try_state::<FloatingWindows>()
        .map(|floating| {
            // One the person is dragging is followed once it is put down.
            let is_still = !floating.is_empty() && !platform::is_pressed();
            let made = if is_still {
                app.webview_windows()
            } else {
                HashMap::new()
            };
            floating.frames(&made, on_top::frame)
        })
        .unwrap_or_default();
    let spot = place::screen_of(&screens, main).map(|screen| {
        let screen = platform::page_screen(made, screen);
        Spot {
            frame: place::frame(&screen, &taken),
            scale: screen.scale,
        }
    });
    Around {
        spot,
        has_window: made.is_some(),
        found: made.and_then(platform::frame),
        is_asking: app
            .try_state::<Operated>()
            .is_some_and(|operated| operated.is_asking()),
        is_away: platform::is_away(),
    }
}

/// On the main thread: has the window come, go or change as it should at the moment.
fn arrange(app: &AppHandle<Wry>) {
    let notices = app.state::<NoticeWindow>();
    let made = app.get_webview_window(LABEL);
    let around = look_around(app, made.as_ref());
    let round = notices.desk().round(&around, Instant::now());
    if round.deed == Some(Deed::Make)
        && let Some(spot) = around.spot
    {
        make(app, spot);
    }
    if let Some(made) = made {
        if let Some(shape) = &round.shape {
            platform::shape(&made, shape);
        }
        if let Some(step) = round.step {
            match step {
                Step::Appear(frame) => platform::show(&made, frame),
                Step::Move(frame) => platform::move_to(&made, frame),
                Step::Leave => platform::hide(&made),
            }
            let showing = notices.desk().stepped(step);
            if let Some(showing) = showing {
                follow_pointer(app, made, showing);
            }
        }
    }
    if round.rings {
        sound::play();
    }
    if round.deed == Some(Deed::Close) {
        close(app);
    }
}

/// On the main thread: makes the window, which stays off the screen until its page has drawn.
fn make(app: &AppHandle<Wry>, spot: Spot) {
    let make = move |app: &AppHandle<Wry>| {
        let notices = app.state::<NoticeWindow>();
        let look = notices.desk().look();
        match build(app, look, spot) {
            Ok(window) => made(app, window, spot),
            Err(error) => {
                tracing::warn!(%error, "could not make the notice window");
                notices.stir(|desk| desk.window_lost(Instant::now()));
            }
        }
    };
    // macOS: at once, so nothing else is kept quiet. Windows: off the main thread, since making a
    // webview waits for its messages.
    #[cfg(target_os = "macos")]
    if let Some(main_thread) = objc2::MainThreadMarker::new() {
        on_top::quiet::quietly(main_thread, || make(app));
    }
    #[cfg(not(target_os = "macos"))]
    {
        let app = app.clone();
        tauri::async_runtime::spawn_blocking(move || make(&app));
    }
}

fn build(app: &AppHandle<Wry>, look: Look, spot: Spot) -> tauri::Result<WebviewWindow> {
    let page = format!("{PAGE}?{}", look.query());
    let builder = WebviewWindowBuilder::new(app, LABEL, WebviewUrl::App(page.into()))
        .title("Claude Manager")
        .inner_size(
            spot.frame.width / spot.scale,
            spot.frame.height / spot.scale,
        )
        .visible(false)
        .focused(false)
        .focusable(false)
        .decorations(false)
        .transparent(true)
        .shadow(false)
        .resizable(false)
        .minimizable(false)
        .maximizable(false)
        .closable(false)
        .always_on_top(true)
        .skip_taskbar(true)
        .accept_first_mouse(true)
        .background_throttling(BackgroundThrottlingPolicy::Disabled)
        .on_page_load(|window, payload| {
            if payload.event() == PageLoadEvent::Started {
                let notices = window.state::<NoticeWindow>();
                notices.stir(|desk| desk.page_started(Instant::now()));
            }
        });
    #[cfg(target_os = "macos")]
    let builder = builder.allow_link_preview(false);
    builder.build()
}

fn made(app: &AppHandle<Wry>, window: WebviewWindow, spot: Spot) {
    browser_chrome::tame(&window);
    let handle = app.clone();
    window.on_window_event(move |event| {
        if matches!(event, WindowEvent::Destroyed) {
            platform::before_close(None);
            let notices = handle.state::<NoticeWindow>();
            notices.stir(|desk| desk.window_lost(Instant::now()));
        }
    });
    on_main_thread(app, move |app| {
        // It took so long that nobody waits for it any more.
        if !app.state::<NoticeWindow>().desk().expects_window() {
            close(app);
            return;
        }
        let spot = look_around(app, Some(&window)).spot.unwrap_or(spot);
        let handle = app.clone();
        let on_keyboard = move |has_it: bool| {
            let notices = handle.state::<NoticeWindow>();
            notices.desk().keyboard_seen(has_it, false);
        };
        platform::adopt(&window, spot.frame, Box::new(on_keyboard));
    });
}

/// On the main thread: the window goes, and its page with it.
fn close(app: &AppHandle<Wry>) {
    let window = app.get_webview_window(LABEL);
    platform::before_close(window.as_ref());
    if let Some(window) = window
        && let Err(error) = window.destroy()
    {
        tracing::warn!(%error, "could not close the notice window");
    }
}

/// Follows the pointer for as long as the window stays on screen this time.
fn follow_pointer(app: &AppHandle<Wry>, window: WebviewWindow, showing: u64) {
    let app = app.clone();
    tauri::async_runtime::spawn(async move {
        let mut clicks = pointer::Clicks::default();
        loop {
            let notices = app.state::<NoticeWindow>();
            let Some(cards) = notices.desk().cards_on_screen(showing) else {
                return;
            };
            let pointer = on_top::pointer();
            let is_over = pointer.is_some_and(|at| cards.iter().any(|card| card.contains(at)));
            let is_pressed = platform::is_pressed();
            if let Some(takes) = clicks.look(is_over, is_pressed) {
                on_main_thread(&app, move |app| {
                    if app.state::<NoticeWindow>().desk().is_showing(showing) {
                        platform::take_clicks(takes);
                    }
                });
            }
            notices.desk().pointer_is(is_over);
            let gives_back = platform::keyboard_is_here(&window)
                .is_some_and(|is_here| notices.desk().keyboard_seen(is_here, is_pressed));
            if gives_back {
                let window = window.clone();
                on_main_thread(&app, move |_| platform::give_keyboard_back(&window));
            }
            tokio::time::sleep(pointer::pause(&cards, pointer)).await;
        }
    });
}

/// The page asks for the keyboard, as the person went into one of its fields, or is done with it.
fn hand_keyboard(app: &AppHandle<Wry>, is_wanted: bool) {
    on_main_thread(app, move |app| {
        let Some(window) = app.get_webview_window(LABEL) else {
            return;
        };
        let notices = app.state::<NoticeWindow>();
        if !is_wanted {
            notices.desk().wants_keyboard(false);
            platform::give_keyboard_back(&window);
            return;
        }
        // Only a click gets anybody into a field, and Windows hands the keyboard over with it.
        let is_here = platform::keyboard_is_here(&window) == Some(true);
        let pointer = on_top::pointer();
        if is_here || notices.desk().may_be_clicked(pointer, Instant::now()) {
            notices.desk().wants_keyboard(true);
            platform::take_keyboard(&window);
        }
    });
}

/// The app quits, and the window goes at once.
pub(crate) fn farewell(app: &AppHandle<Wry>) {
    if let Some(window) = app.get_webview_window(LABEL) {
        platform::hide(&window);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn its_label_is_no_other_windows() {
        assert!(is_notice(LABEL));
        assert!(!is_notice(window::MAIN));
        assert!(!crate::voice::is_capsule(LABEL));
        assert!(!crate::plugin_ui::is_floating(LABEL));
        assert!(!crate::desktop::is_desktop_window(LABEL));
        assert!(!crate::navigation::is_app_window(LABEL));
    }
}
