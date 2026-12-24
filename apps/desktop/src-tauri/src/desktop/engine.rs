//! One session's state, without Tauri: what Linux sent, what the native windows and their pages
//! did, and what follows from each as [`Effect`]s for the session to carry out. Everything from
//! Linux is checked here first; anything wrong ends the session.

mod chooser;
mod effects;
mod frame;
mod host;
mod linux;
mod newest_copy;
mod pages;
mod reopening;
mod sign_in;
#[cfg(test)]
mod tests;
mod throttle;
mod transfer;

use std::collections::{BTreeMap, BTreeSet, VecDeque};
use std::time::Duration;

use cm_desktop_wire::{
    CursorShape, Decoder, MAX_FRAMES_IN_FLIGHT, MAX_WINDOWS, ToGuest, ToHost, VERSION, WindowId,
};
use cm_model::DesktopApp;
use tokio::time::Instant;

pub(super) use self::effects::{
    Chooser, Effect, Listing, Native, NativeState, PageMessage, Screen, Size,
};
use self::newest_copy::NewestCopy;
use self::reopening::Reopening;
pub(super) use self::reopening::{Link, Wanted};
use self::throttle::{Released, Throttle};
pub(super) use self::transfer::DropTarget;
use super::bucket::Bucket;
use super::frame_stats::FrameStats;
use super::frames::Frames;
use super::gate::Intent;
use super::sound::Wish;
use super::surfaces::Surfaces;
use super::violation::Violation;
use crate::linked_window::trust;

/// A size Linux leaves at 0 opens at this, in logical pixels.
const DEFAULT_SIZE: (u32, u32) = (1200, 800);
/// How long a size this computer configured stays one Linux may still be catching up with.
const CATCH_UP: Duration = Duration::from_secs(2);
/// Sizes remembered for that, at most; a live resize sends one per event.
const MAX_RECENT_SIZES: usize = 128;
/// New windows of any kind: menus and tooltips come and go at the person's pace.
const SURFACE_BURST: u32 = 32;
const SURFACE_REFILL: Duration = Duration::from_millis(100);
/// New toplevels, each a native window with a web view.
const TOPLEVEL_BURST: u32 = 6;
const TOPLEVEL_REFILL: Duration = Duration::from_secs(2);
/// Google Chrome's windows open as the person browses, and all at once when it restores its
/// last ones: none of that may end the session. Linux's display program shows at most
/// [`MAX_WINDOWS`] at once, so that is the only count of toplevels held against it, and these
/// stop a flood alone.
const BROWSER_SURFACE_BURST: u32 = 4 * MAX_WINDOWS as u32;
const BROWSER_SURFACE_REFILL: Duration = Duration::from_millis(50);
const BROWSER_TOPLEVEL_BURST: u32 = MAX_WINDOWS as u32;
const BROWSER_TOPLEVEL_REFILL: Duration = Duration::from_millis(500);

#[derive(Debug, Default)]
struct Toplevel {
    is_attached: bool,
    was_attached: bool,
    /// Closed here while Linux kept it (a second close request): its frames are answered and
    /// nothing else of it reaches this computer until Linux closes it too.
    is_abandoned: bool,
    /// The person's last press, key or typed text in its page.
    last_input: Option<Instant>,
    close_requested_at: Option<Instant>,
    /// What Linux last said of them, for a native window made anew.
    title: Option<String>,
    limits: Option<(Option<Size>, Option<Size>)>,
    throttle: Throttle,
    /// The last `configure` sent.
    configured: Option<NativeState>,
    /// The sizes configured lately, and when: a size of Linux among them is an old one.
    recent_sizes: VecDeque<(u32, u32, Instant)>,
    /// Pointer buttons held in its page, which a move or resize needs.
    buttons_down: u8,
}

impl Toplevel {
    /// The same toplevel for another native window, whose page Linux draws everything for.
    fn anew(&self) -> Self {
        let mut throttle = Throttle::default();
        if let Some(title) = &self.title {
            throttle.title(title.clone());
        }
        if let Some((min, max)) = self.limits {
            throttle.limits(min, max);
        }
        Self {
            was_attached: true,
            title: self.title.clone(),
            limits: self.limits,
            throttle,
            ..Self::default()
        }
    }

    fn record_configure(&mut self, state: NativeState, now: Instant) {
        self.configured = Some(state);
        self.forget_old_sizes(now);
        if self.recent_sizes.len() == MAX_RECENT_SIZES {
            self.recent_sizes.pop_front();
        }
        self.recent_sizes
            .push_back((state.width, state.height, now));
    }

    /// Whether Linux reporting this size is only catching up with what was configured.
    fn is_catching_up(&mut self, width: u32, height: u32, now: Instant) -> bool {
        self.forget_old_sizes(now);
        self.configured
            .is_some_and(|state| state.width == width && state.height == height)
            || self
                .recent_sizes
                .iter()
                .any(|(recent_width, recent_height, _)| {
                    (*recent_width, *recent_height) == (width, height)
                })
    }

    fn forget_old_sizes(&mut self, now: Instant) {
        while self
            .recent_sizes
            .front()
            .is_some_and(|(_, _, at)| now.saturating_duration_since(*at) > CATCH_UP)
        {
            self.recent_sizes.pop_front();
        }
    }
}

pub(super) struct Engine {
    /// Which app the session runs: its limits, and what its links are.
    app: DesktopApp,
    decoder: Decoder,
    has_hello: bool,
    /// Linux's sound is played here; not in a linked window, where it would leave the computer
    /// of the account.
    takes_sound: bool,
    /// Linux's hello said that it sends sound.
    linux_has_sound: bool,
    surfaces: Surfaces,
    toplevels: BTreeMap<WindowId, Toplevel>,
    new_surfaces: Bucket,
    new_toplevels: Bucket,
    sign_in_links: Bucket,
    conversation_links: Bucket,
    /// `claude://` links programs in Linux asked for, apart from the person's sign-ins.
    guest_claude_links: Bucket,
    /// The conversation the person asked for before Claude Desktop had a window, and when.
    waiting_conversation: Option<(String, Instant)>,
    page_links: Bucket,
    /// Google Chrome's pages that came before Linux was greeted.
    waiting_pages: Vec<String>,
    /// The person asked for the app while it had no window: the next one is theirs. Nothing
    /// Linux asks for sets it.
    is_awaited: bool,
    /// The person closed the last window that was left, a second time. Not when that one went by
    /// itself: it may have asked them whether to quit, and they said no.
    is_given_up: bool,
    /// What the app is still wanted for when it ends.
    reopening: Reopening,
    frames: Frames,
    stats: FrameStats,
    keys_down: BTreeSet<u32>,
    intent: Intent,
    output: Option<Screen>,
    /// What Linux was last told: this computer shows apps dark.
    dark: bool,
    /// The highest whole scale Linux was told; a frame at a higher one is not for this computer.
    max_scale: u32,
    /// Linux was told an exact scale (`scale_120`): only then may its frames carry one.
    told_scale_120: bool,
    focused: Option<WindowId>,
    /// The toplevel that had the focus last, for a picker shown while none has it.
    last_focused: Option<WindowId>,
    pointer_window: Option<WindowId>,
    /// Files dragged over a window: its toplevel and the surface they are over.
    drag: Option<(WindowId, WindowId)>,
    cursor: CursorShape,
    text_input: Option<PageMessage>,
    has_run: bool,
    /// Linux sent Claude Desktop's icon: once per session, later ones are ignored.
    has_icon: bool,
    chooser: Option<chooser::OpenChooser>,
    pickers: Bucket,
    newest_copy: NewestCopy,
    effects: Vec<Effect>,
}

impl Engine {
    /// A session of Claude Desktop.
    #[cfg(test)]
    pub(super) fn new() -> Self {
        Self::for_app(DesktopApp::Claude)
    }

    pub(super) fn for_app(app: DesktopApp) -> Self {
        let (surfaces, new_surfaces, new_toplevels) = match app {
            DesktopApp::Claude => (
                Surfaces::default(),
                Bucket::new(SURFACE_BURST, SURFACE_REFILL),
                Bucket::new(TOPLEVEL_BURST, TOPLEVEL_REFILL),
            ),
            DesktopApp::Chrome => (
                Surfaces::with_max_toplevels(MAX_WINDOWS),
                Bucket::new(BROWSER_SURFACE_BURST, BROWSER_SURFACE_REFILL),
                Bucket::new(BROWSER_TOPLEVEL_BURST, BROWSER_TOPLEVEL_REFILL),
            ),
        };
        Self {
            app,
            decoder: Decoder::new(),
            has_hello: false,
            takes_sound: !trust::is_guarded(),
            linux_has_sound: false,
            surfaces,
            toplevels: BTreeMap::new(),
            new_surfaces,
            new_toplevels,
            sign_in_links: sign_in::links(),
            conversation_links: sign_in::conversation_links(),
            guest_claude_links: sign_in::links(),
            waiting_conversation: None,
            page_links: pages::links(),
            waiting_pages: Vec::new(),
            is_awaited: false,
            is_given_up: false,
            reopening: Reopening::default(),
            frames: Frames::default(),
            stats: FrameStats::default(),
            keys_down: BTreeSet::new(),
            intent: Intent::new(trust::is_guarded()),
            output: None,
            dark: false,
            max_scale: 1,
            told_scale_120: false,
            focused: None,
            last_focused: None,
            pointer_window: None,
            drag: None,
            cursor: CursorShape::Default,
            text_input: None,
            has_run: false,
            has_icon: false,
            chooser: None,
            pickers: chooser::pickers(),
            newest_copy: NewestCopy::default(),
            effects: Vec::new(),
        }
    }

    pub(super) fn take_effects(&mut self) -> Vec<Effect> {
        std::mem::take(&mut self.effects)
    }

    pub(super) fn focused(&self) -> Option<WindowId> {
        self.focused
    }

    /// The session ends: each window's last smoothness line goes to the log.
    pub(super) fn report(&mut self) {
        self.stats.finish(Instant::now());
    }

    /// A frame of `id` went into its page's channel.
    pub(super) fn frame_handed(&mut self, id: WindowId, now: Instant) {
        self.stats.handed(id, now);
    }

    /// The first message to Linux: the screen, in logical pixels, and light or dark.
    pub(super) fn hello(&mut self, screen: Screen, dark: bool) {
        self.tell_screen(screen);
        self.dark = dark;
        self.guest(ToGuest::Hello {
            version: VERSION,
            scale: screen.scale,
            output_width: screen.width,
            output_height: screen.height,
            dark,
            frames_in_flight: MAX_FRAMES_IN_FLIGHT,
            scale_120: screen.scale_120,
            work_area: Some(screen.work_area),
            sound: self.takes_sound,
        });
        self.send_waiting_pages();
    }

    /// Whether both sides know sound, and it may be heard here.
    pub(super) fn has_sound(&self) -> bool {
        self.takes_sound && self.linux_has_sound
    }

    /// Tells Linux whether its sound is played here now, and how late it is heard. One from
    /// before sound would not know the message.
    pub(super) fn sound(&mut self, Wish { wanted, delay_ms }: Wish) {
        if self.has_sound() {
            self.guest(ToGuest::Sound { wanted, delay_ms });
        }
    }

    /// This computer switched between light and dark; every window reports it, Linux hears
    /// it once.
    pub(super) fn appearance(&mut self, dark: bool) {
        if self.output.is_some() && self.dark != dark {
            self.dark = dark;
            self.guest(ToGuest::Appearance { dark });
        }
    }

    /// The screen the session's windows are on, when it changes: its exact scale alone too
    /// (125 % and 150 % both have the whole scale 2), or its work area alone (the Dock hides).
    pub(super) fn output(&mut self, screen: Screen) {
        if self.output.is_some() && self.output != Some(screen) {
            self.tell_screen(screen);
            self.guest(ToGuest::Output {
                scale: screen.scale,
                width: screen.width,
                height: screen.height,
                scale_120: screen.scale_120,
                work_area: Some(screen.work_area),
            });
        }
    }

    fn tell_screen(&mut self, screen: Screen) {
        self.output = Some(screen);
        self.max_scale = self.max_scale.max(screen.scale);
        self.told_scale_120 |= screen.scale_120.is_some();
    }

    /// Bytes from Linux. What they change in the windows comes out once, at the end.
    pub(super) fn receive_bytes(&mut self, bytes: &[u8], now: Instant) -> Result<(), Violation> {
        self.decoder.push(bytes);
        while let Some((message, payload)) = self.decoder.next::<ToHost>()? {
            match message.validate(payload.len()) {
                // Broken sound is only no sound.
                Err(_) if matches!(message, ToHost::Sound { .. }) => continue,
                checked => checked?,
            }
            self.receive(message, &payload, now)?;
        }
        self.tick(now);
        Ok(())
    }

    /// Lets out what waited for its budget.
    pub(super) fn tick(&mut self, now: Instant) {
        let ids: Vec<WindowId> = self.toplevels.keys().copied().collect();
        for toplevel in ids {
            let Some(state) = self.toplevels.get_mut(&toplevel) else {
                continue;
            };
            for released in state.throttle.release(now) {
                match released {
                    Released::Native(change) => self.native(toplevel, change),
                    Released::Page(message) => self.page(toplevel, message),
                    Released::Surface(id) => self.send_surface(toplevel, id),
                }
            }
        }
    }

    /// When [`Self::tick`] has something to let out.
    pub(super) fn wake_at(&mut self, now: Instant) -> Option<Instant> {
        self.toplevels
            .values_mut()
            .filter_map(|state| state.throttle.next_at(now))
            .min()
    }

    /// The person opened the desktop app: its windows may come forward for a moment, and with
    /// none yet, the next one is the window they wait for.
    pub(super) fn opened(&mut self, now: Instant) {
        self.intent.opened(now);
        self.is_awaited = self.toplevels.is_empty();
    }

    fn send_surface(&mut self, toplevel: WindowId, id: WindowId) {
        let Some(surface) = self.surfaces.get(id) else {
            return;
        };
        let (x, y) = self.surfaces.offset(id);
        let message = PageMessage::Surface {
            id,
            role: surface.role,
            parent: surface.parent,
            x,
            y,
            width: surface.geometry.width,
            height: surface.geometry.height,
        };
        self.page(toplevel, message);
    }

    fn is_attached(&self, toplevel: WindowId) -> bool {
        self.toplevels
            .get(&toplevel)
            .is_some_and(|state| state.is_attached)
    }

    /// Only a page that listens gets messages; one that attaches later gets the whole state.
    fn page(&mut self, toplevel: WindowId, message: PageMessage) {
        if self.is_attached(toplevel) {
            self.effects.push(Effect::Page(toplevel, message));
        }
    }

    /// A window closed here while Linux kept it gets nothing more.
    fn native(&mut self, toplevel: WindowId, native: Native) {
        let is_abandoned = self
            .toplevels
            .get(&toplevel)
            .is_some_and(|state| state.is_abandoned);
        if !is_abandoned || matches!(native, Native::Destroy) {
            self.effects.push(Effect::Native(toplevel, native));
        }
    }

    /// Opens a toplevel's native window at the size it has in Linux.
    fn create(&mut self, toplevel: WindowId, awaited: bool, now: Instant) {
        let (width, height) = self
            .surfaces
            .get(toplevel)
            .map(|surface| (surface.geometry.width, surface.geometry.height))
            .filter(|(width, height)| *width > 0 && *height > 0)
            .unwrap_or(DEFAULT_SIZE);
        let focus = self.intent.allows_focus(now, self.focused.is_some());
        self.native(
            toplevel,
            Native::Create {
                width,
                height,
                focus,
                awaited,
            },
        );
    }

    /// Sends the page the surface moves that wait, before something that needs them.
    fn flush_surfaces(&mut self, toplevel: WindowId) {
        let Some(state) = self.toplevels.get_mut(&toplevel) else {
            return;
        };
        for id in state.throttle.take_surfaces() {
            self.send_surface(toplevel, id);
        }
    }

    fn guest(&mut self, message: ToGuest) {
        self.effects.push(Effect::Guest(message));
    }

    /// Keys held when the session's windows lose the keyboard would stay down in Linux.
    fn lose_focus(&mut self) {
        for code in std::mem::take(&mut self.keys_down) {
            self.guest(ToGuest::Key {
                code,
                pressed: false,
                time: None,
            });
        }
        self.focused = None;
        self.guest(ToGuest::KeyboardFocus { id: None });
    }
}
