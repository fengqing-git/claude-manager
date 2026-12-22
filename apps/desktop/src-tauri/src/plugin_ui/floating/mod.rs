//! Plugins' floating windows (`docs/desktop.md`〈浮動視窗〉): one of a plugin's pages in a small
//! window in a corner of the screen, above all others. The daemon says which should be there
//! (`wanted`); they come up without taking the focus, so what the person types goes on going
//! where it went. The page in them is framed like any other plugin page, in the app's own
//! `plugin.html`, which draws the strip with the plugin's name above it.

mod layout;
mod place;
mod stage;

use std::collections::HashMap;
use std::sync::{Mutex, MutexGuard, PoisonError};
use std::time::Duration;

use cm_proto::method::PluginWindowClosed;
use cm_proto::{ClosedFloatingWindow, FloatingWindow, FloatingWindowEnd};
use tauri::{
    AppHandle, Manager, WebviewUrl, WebviewWindow, WebviewWindowBuilder, WindowEvent, Wry,
};
use tokio::sync::Notify;

use self::layout::Tile;
use self::stage::{Now, Stage, Step};
use super::plugin_windows::{PAGE, PluginWindows, WindowPage};
use crate::link::DaemonLink;
use crate::on_top::geometry::{Rect, Screen, pick};
use crate::on_top::{self, Layer};
use crate::operated::Operated;
use crate::{browser_chrome, dock, lifecycle, notice_window};

/// The glass's corners.
#[cfg(target_os = "macos")]
const RADIUS: f64 = 22.0;
/// A page that has not painted by then shows as it is.
const PAINT_PATIENCE: Duration = Duration::from_millis(1500);
/// How often to look for a screen again while there is none, as when every display sleeps.
const SCREEN_PAUSE: Duration = Duration::from_secs(2);
/// How long telling the daemon of the windows that go with the app may take.
const FAREWELL_LIMIT: Duration = Duration::from_secs(1);

/// The floating windows here.
#[derive(Default)]
pub(crate) struct FloatingWindows {
    /// In the order they appear, the newest last, which is how they lie one over another. A
    /// window that is missing went from here.
    open: Mutex<Vec<Open>>,
    /// Told when something had to wait for a screen.
    no_screen: Notify,
}

struct Open {
    /// A page opened again has another one.
    label: String,
    window: FloatingWindow,
    stage: Stage,
}

impl Open {
    fn tile(&self) -> Tile {
        Tile {
            size: (self.window.width, self.window.height),
            corner: self.window.corner,
            stage: self.stage,
        }
    }
}

fn page_of(window: &FloatingWindow) -> WindowPage {
    WindowPage {
        plugin: window.plugin.clone(),
        slug: window.slug.clone(),
        page: window.page.clone(),
        title: window.title.clone(),
        floating: Some(window.id.clone()),
    }
}

impl FloatingWindows {
    fn lock(&self) -> MutexGuard<'_, Vec<Open>> {
        self.open.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Takes `wanted` as what should be open: the labels to close, and the windows to open.
    fn take(&self, wanted: Vec<FloatingWindow>) -> (Vec<String>, Vec<FloatingWindow>) {
        let mut open = self.lock();
        let wanted: Vec<(String, FloatingWindow)> = wanted
            .into_iter()
            .map(|window| (page_of(&window).label(), window))
            .collect();
        let unwanted = open
            .extract_if(.., |open| {
                wanted.iter().all(|(label, _)| *label != open.label)
            })
            .map(|open| open.label)
            .collect();
        let mut new = Vec::new();
        for (label, window) in wanted {
            if open.iter().all(|open| open.label != label) {
                new.push(window.clone());
                open.push(Open {
                    label,
                    window,
                    stage: Stage::default(),
                });
            }
        }
        (unwanted, new)
    }

    /// The window `label` is no more, or could not be made: what the daemon is to hear of it.
    /// Nothing of one that is missing here already, which the daemon wanted gone.
    fn remove(&self, label: &str, reason: FloatingWindowEnd) -> Option<ClosedFloatingWindow> {
        let mut open = self.lock();
        let at = open.iter().position(|open| open.label == label)?;
        Some(ClosedFloatingWindow {
            id: open.remove(at).window.id,
            reason,
        })
    }

    /// The page of the window `label` is there, which appears now, after all the others. False
    /// for a window that is wanted no more.
    fn painted(&self, label: &str) -> bool {
        let mut open = self.lock();
        let Some(at) = open.iter().position(|open| open.label == label) else {
            return false;
        };
        if open[at].stage.painted() {
            open[at..].rotate_left(1);
        }
        true
    }

    /// What each of the windows that are `made`, by label, has to do now ([`stage`], [`layout`]),
    /// the oldest first. One that shows goes above the others, on Windows also one that moves:
    /// done in this order, the newest stays on top where they overlap.
    fn steps<W>(
        &self,
        mut made: HashMap<String, W>,
        frame_of: impl Fn(&W) -> Option<Rect>,
        now: Now,
        screens: &[Screen],
        target: Option<&Screen>,
    ) -> Vec<(W, Step)> {
        let mut open = self.lock();
        let mut here: Vec<(W, &mut Open)> = open
            .iter_mut()
            .filter_map(|open| Some((made.remove(&open.label)?, open)))
            .collect();
        for (window, open) in &mut here {
            if let Some(frame) = frame_of(window) {
                open.stage.found_at(frame);
            }
        }
        let tiles: Vec<Tile> = here.iter().map(|(_, open)| open.tile()).collect();
        let places = layout::places(&tiles, now, screens, target);
        let mut steps = Vec::new();
        for ((window, open), place) in here.into_iter().zip(places) {
            let step = open.stage.step(now, place);
            steps.extend(step.map(|step| (window, step)));
        }
        if open.iter().any(|open| open.stage.is_behind(now)) {
            self.no_screen.notify_one();
        }
        steps
    }

    fn has(&self, label: &str) -> bool {
        self.lock().iter().any(|open| open.label == label)
    }

    pub(crate) fn is_empty(&self) -> bool {
        self.lock().is_empty()
    }

    /// Where they are on screen, or come back to. The person may have dragged one since: those
    /// that are `made`, by label, are looked for again.
    pub(crate) fn frames<W>(
        &self,
        made: &HashMap<String, W>,
        frame_of: impl Fn(&W) -> Option<Rect>,
    ) -> Vec<Rect> {
        let mut open = self.lock();
        for open in open.iter_mut() {
            if let Some(frame) = made.get(&open.label).and_then(&frame_of) {
                open.stage.found_at(frame);
            }
        }
        let spots = open.iter().filter_map(|open| open.stage.spot());
        spots.map(|spot| spot.frame).collect()
    }
}

/// Opens the windows in `wanted` that are missing and closes the others.
pub(super) fn sync(app: &AppHandle<Wry>, wanted: Vec<FloatingWindow>) {
    let (unwanted, new) = app.state::<FloatingWindows>().take(wanted);
    for label in unwanted {
        // One that is still being made goes as soon as it is there (`follow`).
        if let Some(window) = app.get_webview_window(&label) {
            destroy(&window);
        }
    }
    for window in new {
        open(app, window);
    }
}

fn destroy(window: &WebviewWindow) {
    if let Err(error) = window.destroy() {
        tracing::warn!(%error, window = %window.label(), "could not close a floating window");
    }
}

fn open(app: &AppHandle<Wry>, window: FloatingWindow) {
    let page = page_of(&window);
    let label = page.label();
    if let Err(error) = page.check() {
        tracing::warn!(error = %error.message, "left out a floating window");
        ended(app, &label, FloatingWindowEnd::Lost);
        return;
    }
    let make = move |app: &AppHandle<Wry>| {
        let label = page.label();
        app.state::<PluginWindows>().insert(page);
        match build(app, &label, &window) {
            Ok(made) => follow(app, made),
            Err(error) => {
                tracing::warn!(%error, window = %label, "could not open a floating window");
                app.state::<PluginWindows>().forget(&label);
                ended(app, &label, FloatingWindowEnd::Lost);
            }
        }
    };
    // macOS: at once on the main thread, so nothing else is kept quiet. Windows: off it, since
    // making a webview waits for the main thread's messages.
    #[cfg(target_os = "macos")]
    {
        let handle = app.clone();
        let scheduled = app.run_on_main_thread(move || {
            if let Some(main_thread) = objc2::MainThreadMarker::new() {
                on_top::quiet::quietly(main_thread, || make(&handle));
            }
        });
        if let Err(error) = scheduled {
            tracing::warn!(%error, window = %label, "could not open a floating window");
            ended(app, &label, FloatingWindowEnd::Lost);
        }
    }
    #[cfg(not(target_os = "macos"))]
    {
        let app = app.clone();
        tauri::async_runtime::spawn_blocking(move || make(&app));
    }
}

fn build(
    app: &AppHandle<Wry>,
    label: &str,
    window: &FloatingWindow,
) -> tauri::Result<WebviewWindow> {
    let height = f64::from(window.height) + place::HEADER;
    let builder = WebviewWindowBuilder::new(app, label, WebviewUrl::App(PAGE.into()))
        .title(&window.title)
        .inner_size(f64::from(window.width), height)
        .visible(false)
        .focused(false)
        .resizable(false)
        .maximizable(false)
        .minimizable(false)
        .decorations(false)
        .shadow(true)
        // As it is made: only then does Windows put a background app's window above the one
        // in front.
        .always_on_top(true)
        .visible_on_all_workspaces(true)
        .skip_taskbar(true)
        .accept_first_mouse(true);
    #[cfg(target_os = "macos")]
    let builder = {
        use tauri::window::{Effect, EffectState, EffectsBuilder};
        builder
            .transparent(true)
            // A window's own theme would be the whole app's: the glass follows the system, as
            // the main window's does, and the page draws in the app's look over it.
            .theme(None)
            .effects(
                EffectsBuilder::new()
                    .effects([Effect::LiquidGlassRegular, Effect::Popover])
                    .state(EffectState::Active)
                    .radius(RADIUS)
                    .build(),
            )
            .allow_link_preview(false)
    };
    #[cfg(not(target_os = "macos"))]
    let builder = {
        let theme = app.state::<PluginWindows>().shown_theme(app);
        builder
            .theme(Some(theme))
            .background_color(background(theme))
    };
    builder.build()
}

/// What shows before the page draws.
#[cfg(not(target_os = "macos"))]
fn background(theme: tauri::Theme) -> tauri::window::Color {
    use tauri::window::Color;
    match theme {
        tauri::Theme::Dark => Color(0x2a, 0x2a, 0x2d, 0xff),
        _ => Color(0xff, 0xff, 0xff, 0xff),
    }
}

fn follow(app: &AppHandle<Wry>, window: WebviewWindow) {
    browser_chrome::tame(&window);
    let label = window.label().to_owned();
    let (handle, gone) = (app.clone(), label.clone());
    window.on_window_event(move |event| {
        if matches!(event, WindowEvent::Destroyed) {
            handle.state::<PluginWindows>().forget(&gone);
            ended(&handle, &gone, FloatingWindowEnd::ByPerson);
        }
    });
    // Wanted no more by the time it was made, when there was nothing to close yet (`sync`).
    if !app.state::<FloatingWindows>().has(&label) {
        app.state::<PluginWindows>().forget(&label);
        destroy(&window);
        return;
    }
    let app = app.clone();
    tauri::async_runtime::spawn(async move {
        tokio::time::sleep(PAINT_PATIENCE).await;
        show(&app, &label);
    });
}

/// The page of the window `label` is there, or was waited for long enough: it goes on screen.
pub(super) fn show(app: &AppHandle<Wry>, label: &str) {
    if app.state::<FloatingWindows>().painted(label) {
        arrange(app);
    }
}

/// Follows who operates this computer and who asks to, which the windows here give way to.
pub(super) fn follow_operated(app: &AppHandle<Wry>) {
    let Some(operated) = app.try_state::<Operated>() else {
        return;
    };
    let (mut operator, mut asking) = (operated.watch(), operated.watch_asking());
    let app = app.clone();
    tauri::async_runtime::spawn(async move {
        loop {
            let changed = tokio::select! {
                changed = operator.changed() => changed,
                changed = asking.changed() => changed,
                () = screen_awaited(&app) => Ok(()),
            };
            if changed.is_err() {
                return;
            }
            arrange(&app);
        }
    });
}

/// Something has waited for a screen for a while.
async fn screen_awaited(app: &AppHandle<Wry>) {
    app.state::<FloatingWindows>().no_screen.notified().await;
    tokio::time::sleep(SCREEN_PAUSE).await;
}

/// Puts every window here as it should be at the moment ([`stage`], [`layout`]).
fn arrange(app: &AppHandle<Wry>) {
    let handle = app.clone();
    if let Err(error) = app.run_on_main_thread(move || arrange_now(&handle)) {
        tracing::warn!(%error, "could not arrange the floating windows");
    }
}

fn arrange_now(app: &AppHandle<Wry>) {
    let screens = on_top::screens(app);
    let target = screen_of_pointer(&screens);
    let now = app.try_state::<Operated>().map_or(
        Now {
            is_asking: false,
            is_operated: false,
        },
        |operated| Now {
            is_asking: operated.is_asking(),
            is_operated: operated.operator().is_some(),
        },
    );
    let made = app.webview_windows();
    let windows = app.state::<FloatingWindows>();
    for (window, step) in windows.steps(made, on_top::frame, now, &screens, target) {
        match step {
            Step::Appear(frame) => {
                on_top::show_at(&window, frame, Layer::Window);
                ask_for_attention(app, &window);
            }
            Step::ComeBack(frame) => on_top::show_at(&window, frame, Layer::Window),
            Step::Move(frame) => on_top::move_to(&window, frame),
            Step::Leave => on_top::hide(&window),
        }
    }
    // Which keeps clear of the windows here.
    notice_window::make_room(app);
}

fn screen_of_pointer(screens: &[Screen]) -> Option<&Screen> {
    on_top::pointer()
        .and_then(|pointer| pick(screens, pointer))
        .or_else(|| screens.first())
}

/// One bounce of the Dock icon, unless the person is in the app already or keeps the icon away:
/// an app opened out of the way has it for a moment all the same. Windows shows no button for
/// the window to flash.
fn ask_for_attention(app: &AppHandle<Wry>, window: &WebviewWindow) {
    let keeps_icon = !dock::is_hidden(app)
        && (lifecycle::has_shown(app) || !dock::starts_in_background(app, true));
    if cfg!(target_os = "macos")
        && keeps_icon
        && let Err(error) =
            window.request_user_attention(Some(tauri::UserAttentionType::Informational))
    {
        tracing::debug!(%error, "could not bounce the Dock icon");
    }
}

/// The window `label` is no more, or could not be made: the daemon hears why, unless it wanted
/// the window gone itself.
fn ended(app: &AppHandle<Wry>, label: &str, reason: FloatingWindowEnd) {
    let Some(closed) = app.state::<FloatingWindows>().remove(label, reason) else {
        return;
    };
    notice_window::make_room(app);
    let link = app.state::<DaemonLink>().inner().clone();
    tauri::async_runtime::spawn(async move {
        tell(&link, closed).await;
    });
}

async fn tell(link: &DaemonLink, closed: ClosedFloatingWindow) {
    if let Err(error) = link.call_typed::<PluginWindowClosed>(closed).await {
        tracing::debug!(code = %error.code, "could not say that a floating window is gone");
    }
}

/// The person quits the app, and these windows with it. Blocking, for a moment at most.
pub(crate) fn farewell(app: &AppHandle<Wry>) {
    let closed: Vec<ClosedFloatingWindow> = app
        .state::<FloatingWindows>()
        .lock()
        .drain(..)
        .map(|open| ClosedFloatingWindow {
            id: open.window.id,
            reason: FloatingWindowEnd::ByPerson,
        })
        .collect();
    if closed.is_empty() {
        return;
    }
    let link = app.state::<DaemonLink>().inner().clone();
    tauri::async_runtime::block_on(async {
        let all = futures::future::join_all(closed.into_iter().map(|closed| tell(&link, closed)));
        let _ = tokio::time::timeout(FAREWELL_LIMIT, all).await;
    });
}

#[cfg(test)]
mod tests {
    use cm_proto::FloatingCorner;

    use super::stage::tests::{ASKING, OPERATED, QUIET};
    use super::*;
    use crate::on_top::geometry::tests::mac_screens;

    const FIRST: &str = "c2d7a1b04f6e4f0d8a3b5e9c7d1f2a60";
    const SECOND: &str = "5f0c8a527c1e4b0e9a562d4c1f7b9e10";

    fn window(page: &str, id: &str) -> FloatingWindow {
        FloatingWindow {
            id: id.into(),
            plugin: "0f8fad5b-d9cb-469f-a165-70867728950e".into(),
            slug: "weather".into(),
            name: "Weather".into(),
            page: page.into(),
            title: "Storm".into(),
            width: 380,
            height: 196,
            corner: FloatingCorner::Auto,
        }
    }

    fn label(page: &str, id: &str) -> String {
        page_of(&window(page, id)).label()
    }

    #[test]
    fn opens_what_is_missing_and_closes_what_is_not_wanted() {
        let windows = FloatingWindows::default();
        let (storm, rain) = (window("storm", FIRST), window("rain", SECOND));
        let (unwanted, new) = windows.take(vec![storm.clone(), rain.clone()]);
        assert!(unwanted.is_empty());
        assert_eq!(new, [storm.clone(), rain.clone()]);
        // Listed again: they stay as they are.
        assert_eq!(
            windows.take(vec![rain.clone(), storm]),
            (Vec::new(), Vec::new())
        );
        let (unwanted, new) = windows.take(vec![rain]);
        assert_eq!(unwanted, [label("storm", FIRST)]);
        assert!(new.is_empty());
        assert!(!windows.is_empty());
        assert_eq!(windows.take(Vec::new()).0, [label("rain", SECOND)]);
        assert!(windows.is_empty());
    }

    #[test]
    fn a_page_opened_again_at_once_is_not_touched_by_the_end_of_the_window_before() {
        let windows = FloatingWindows::default();
        let (first, second) = (label("storm", FIRST), label("storm", SECOND));
        windows.take(vec![window("storm", FIRST)]);
        assert_eq!(windows.take(Vec::new()).0, [label("storm", FIRST)]);
        let (_, new) = windows.take(vec![window("storm", SECOND)]);
        assert_eq!(new, [window("storm", SECOND)]);

        // Only now is the first one gone, and the wait for its page over.
        assert_eq!(windows.remove(&first, FloatingWindowEnd::ByPerson), None);
        assert!(!windows.painted(&first));
        let stage_of = |open: &Open| (open.label.clone(), open.stage);
        let stages: Vec<_> = windows.lock().iter().map(stage_of).collect();
        assert_eq!(stages, [(second, Stage::Blank)]);

        // The two lists may also come as one.
        let windows = FloatingWindows::default();
        windows.take(vec![window("storm", FIRST)]);
        assert_eq!(
            windows.take(vec![window("storm", SECOND)]),
            (vec![first], vec![window("storm", SECOND)])
        );
    }

    #[test]
    fn the_daemon_hears_once_why_a_window_is_gone() {
        for reason in [FloatingWindowEnd::ByPerson, FloatingWindowEnd::Lost] {
            let windows = FloatingWindows::default();
            windows.take(vec![window("storm", FIRST)]);
            let gone = label("storm", FIRST);
            let told = ClosedFloatingWindow {
                id: FIRST.into(),
                reason,
            };
            assert_eq!(windows.remove(&gone, reason), Some(told));
            assert_eq!(windows.remove(&gone, reason), None);
            assert!(windows.is_empty());
        }
    }

    /// How the windows lie one over another, the topmost last.
    #[derive(Default)]
    struct Pile(Vec<String>);

    impl Pile {
        /// What [`arrange_now`] does, where one that shows or moves goes on top.
        fn arrange(&mut self, windows: &FloatingWindows, now: Now) {
            let screens = mac_screens();
            let name = |open: &Open| (open.label.clone(), open.label.clone());
            let made: HashMap<String, String> = windows.lock().iter().map(name).collect();
            let steps = windows.steps(made, |_| None, now, &screens, screens.first());
            for (label, step) in steps {
                self.0.retain(|other| *other != label);
                if step != Step::Leave {
                    self.0.push(label);
                }
            }
        }
    }

    #[test]
    fn the_newest_stays_on_top_whenever_they_all_show_or_move_again() {
        let ids: Vec<String> = (0..8).map(|at| format!("{at:032x}")).collect();
        let windows = FloatingWindows::default();
        windows.take(ids.iter().map(|id| window("storm", id)).collect());
        let mut pile = Pile::default();

        // Their pages are there in another order than they were asked for.
        let appeared = [3, 0, 7, 1, 2, 6, 5, 4].map(|at: usize| label("storm", &ids[at]));
        let (before, meanwhile) = appeared.split_at(6);
        for label in before {
            assert!(windows.painted(label));
            pile.arrange(&windows, QUIET);
        }
        assert_eq!(pile.0, before);
        pile.arrange(&windows, ASKING);
        assert!(pile.0.is_empty());
        for label in meanwhile {
            assert!(windows.painted(label));
        }
        // Only now is the wait for each page over, which is there already.
        for id in &ids {
            assert!(windows.painted(&label("storm", id)));
        }
        for now in [QUIET, OPERATED, QUIET] {
            pile.arrange(&windows, now);
            assert_eq!(pile.0, appeared, "{now:?}");
        }
        pile.arrange(&windows, ASKING);
        pile.arrange(&windows, OPERATED);
        assert_eq!(pile.0, appeared, "back with the bar");
    }

    #[test]
    fn one_that_was_dragged_is_where_it_was_put_down() {
        let windows = FloatingWindows::default();
        windows.take(vec![window("storm", FIRST)]);
        let storm = label("storm", FIRST);
        let made = HashMap::from([(storm.clone(), storm.clone())]);
        let screens = mac_screens();
        assert!(windows.frames(&made, |_| None).is_empty(), "not on screen");
        assert!(windows.painted(&storm));
        windows.steps(made.clone(), |_| None, QUIET, &screens, screens.first());
        let corner = windows.frames(&made, |_| None);
        assert_eq!(corner.len(), 1);

        let aside = Rect {
            x: corner[0].x - 300.0,
            ..corner[0]
        };
        assert_eq!(windows.frames(&made, |_| Some(aside)), [aside]);
        // Nobody looks while it is dragged on: it is where it was last.
        let nothing: HashMap<String, String> = HashMap::new();
        assert_eq!(windows.frames(&nothing, |_| None), [aside]);
    }

    #[test]
    fn one_wanted_no_more_while_it_is_made_is_known() {
        let windows = FloatingWindows::default();
        windows.take(vec![window("storm", FIRST)]);
        assert!(windows.has(&label("storm", FIRST)));
        windows.take(Vec::new());
        assert!(!windows.has(&label("storm", FIRST)));
    }
}
