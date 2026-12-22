//! What the notice window goes by: the notices, what its page draws of them, and what goes on
//! around it. It decides what is to be done with the window and tells the page; doing it is for
//! the rest (`super`).

use std::time::{Duration, Instant};

use cm_model::Preferences;
use cm_proto::DeskNotices;
use cm_proto::method::Call;
use tauri::ipc::{Channel, InvokeResponseBody};

use super::feed::Update;
use super::gate::{self, Refusal};
use super::keyboard::{Keyboard, Seen};
use super::life::{Deed, Life};
use super::list::List;
use super::stage::{self, Stage, Step};
use super::{place, pointer};
use crate::on_top::geometry::{Point, Rect};
use crate::on_top::look::Look;

/// A background service that went away may be back this soon, as after an update.
const LINK_PATIENCE: Duration = Duration::from_secs(15);

/// Whether the background service is there.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
enum Link {
    /// It never was.
    #[default]
    None,
    Up,
    Lost {
        since: Instant,
    },
}

/// Where the window belongs, and how many units of the screen a pixel of its page takes there.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(super) struct Spot {
    pub(super) frame: Rect,
    pub(super) scale: f64,
}

/// What there is around the window at the moment.
#[derive(Debug, Clone, Copy, Default)]
pub(super) struct Around {
    /// None while there is no screen.
    pub(super) spot: Option<Spot>,
    pub(super) has_window: bool,
    /// Where the window is.
    pub(super) found: Option<Rect>,
    pub(super) is_asking: bool,
    pub(super) is_away: bool,
}

/// What is to be done now, in this order.
#[derive(Debug, Default, PartialEq)]
pub(super) struct Round {
    pub(super) deed: Option<Deed>,
    /// The parts of the window that are drawn on, when they changed.
    pub(super) shape: Option<Vec<Rect>>,
    pub(super) step: Option<Step>,
    pub(super) rings: bool,
}

#[derive(Default)]
pub(super) struct Desk {
    list: List,
    look: Look,
    link: Link,
    is_operated: bool,
    has_sound: bool,
    /// A new card has not been heard yet.
    owes_sound: bool,
    life: Life,
    stage: Stage,
    keyboard: Keyboard,
    /// The page's feed, while there is a page that asked for it.
    page: Option<Channel<InvokeResponseBody>>,
    /// What the page draws, in its own pixels from its top left corner.
    cards: Vec<Rect>,
    /// Of the spot the window was last given.
    scale: f64,
    shape: Vec<Rect>,
    is_inside: bool,
    /// How many times the window came on screen: whoever follows the pointer for an earlier time
    /// is done.
    showing: u64,
}

impl Desk {
    fn tell(&self, update: &Update<'_>) {
        let Some(page) = &self.page else {
            return;
        };
        let sent = serde_json::to_string(update)
            .map_err(tauri::Error::from)
            .and_then(|json| page.send(InvokeResponseBody::Json(json)));
        if let Err(error) = sent {
            tracing::debug!(%error, "could not tell the notice window's page");
        }
    }

    fn tell_all(&self) {
        self.tell(&Update::State {
            look: self.look.into(),
            connected: self.link == Link::Up,
            is_operated: self.is_operated,
            is_shown: self.stage.frame().is_some(),
            notices: self.list.get(),
        });
    }

    /// The page listens from now on.
    pub(super) fn attach(&mut self, page: Channel<InvokeResponseBody>) {
        self.page = Some(page);
        self.tell_all();
    }

    /// The page loads, which it also does again after a crash: nothing is drawn, and nobody
    /// listens.
    pub(super) fn page_started(&mut self, at: Instant) {
        self.life.started_again(at);
        self.forget_page();
    }

    fn forget_page(&mut self) {
        self.page = None;
        self.cards.clear();
        self.shape.clear();
        self.is_inside = false;
    }

    /// The page draws `cards` now.
    pub(super) fn drawn(&mut self, cards: Vec<Rect>) {
        self.life.arrived();
        self.cards = cards;
    }

    pub(super) fn take(&mut self, notices: DeskNotices) {
        if let Some(taken) = self.list.take(notices) {
            self.owes_sound = !self.list.is_empty() && (self.owes_sound || taken.has_news);
            self.tell_notices();
        }
    }

    /// Until the link is up nothing is told, and everything at once then.
    fn tell_notices(&self) {
        if self.link == Link::Up {
            self.tell(&Update::Notices {
                notices: self.list.get(),
            });
        }
    }

    /// The background service is there and has these `notices`; none when it could not say.
    pub(super) fn connected(&mut self, notices: Option<DeskNotices>) {
        match notices {
            Some(notices) => self.take(notices),
            None => {
                self.list = List::default();
                self.owes_sound = false;
                self.tell_notices();
            }
        }
        if self.link != Link::Up {
            self.link = Link::Up;
            self.tell_all();
        }
    }

    pub(super) fn disconnected(&mut self, at: Instant) {
        if self.link == Link::Up {
            self.link = Link::Lost { since: at };
            self.tell(&Update::Connection { connected: false });
        }
    }

    pub(super) fn follow_preferences(&mut self, preferences: &Preferences) {
        self.has_sound = preferences.notices.sound;
        let look = Look::of(preferences);
        if look != self.look {
            self.look = look;
            self.tell(&Update::Look { look: look.into() });
        }
    }

    pub(super) fn look(&self) -> Look {
        self.look
    }

    /// Whether someone else operates this computer.
    pub(super) fn operated(&mut self, is_operated: bool) {
        if std::mem::replace(&mut self.is_operated, is_operated) != is_operated {
            self.tell(&Update::Operated { is_operated });
        }
    }

    /// Whether anything here may change by itself, so that somebody has to look now and then.
    pub(super) fn needs_looks(&self) -> bool {
        self.life.is_there() || !self.list.is_empty()
    }

    /// Whether a window that was asked for is still to come.
    pub(super) fn expects_window(&self) -> bool {
        self.life.is_there()
    }

    pub(super) fn round(&mut self, around: &Around, at: Instant) -> Round {
        let is_cut_off = match self.link {
            Link::Up => false,
            Link::None => true,
            Link::Lost { since } => at.duration_since(since) >= LINK_PATIENCE,
        };
        let is_held = around.is_asking || around.is_away || is_cut_off;
        // One that is still going makes room first.
        let may_come = around.spot.is_some() && !around.has_window && !is_held;
        // The page keeps a card with words half written after its notice went.
        let is_wanted = !self.list.is_empty() || !self.cards.is_empty();
        let deed = self.life.step(is_wanted, may_come, at);
        if deed == Some(Deed::Close) {
            self.forget_page();
        }
        if let Some(found) = around.found {
            self.stage.found_at(found);
        }
        let now = stage::Now {
            has_cards: around.has_window && !self.cards.is_empty(),
            is_asking: around.is_asking,
            is_away: around.is_away || is_cut_off,
        };
        let step = self.stage.step(now, around.spot.map(|spot| spot.frame), at);
        if let Some(spot) = around.spot {
            self.scale = spot.scale;
        }
        let is_shown = self.stage.frame().is_some();
        Round {
            deed,
            shape: self.new_shape(),
            step,
            rings: is_shown && std::mem::take(&mut self.owes_sound) && self.has_sound,
        }
    }

    fn new_shape(&mut self) -> Option<Vec<Rect>> {
        let shape = place::drawn(self.stage.frame()?, &self.cards, self.scale);
        if shape == self.shape {
            return None;
        }
        self.shape.clone_from(&shape);
        Some(shape)
    }

    /// The window did as `step` says; which showing it is, when it has just come on screen.
    pub(super) fn stepped(&mut self, step: Step) -> Option<u64> {
        let is_shown = step != Step::Leave;
        self.tell(&Update::Screen { is_shown });
        match step {
            Step::Appear(_) => {
                self.showing += 1;
                Some(self.showing)
            }
            Step::Move(_) => None,
            Step::Leave => {
                self.showing += 1;
                self.pointer_is(false);
                self.keyboard_seen(false, false);
                None
            }
        }
    }

    pub(super) fn is_showing(&self, showing: u64) -> bool {
        self.showing == showing
    }

    /// Where on the screen the cards are, for as long as `showing` lasts.
    pub(super) fn cards_on_screen(&self, showing: u64) -> Option<Vec<Rect>> {
        let frame = self.stage.frame().filter(|_| self.is_showing(showing))?;
        Some(pointer::on_screen(&self.cards, frame, self.scale))
    }

    /// Whether the pointer is on a card.
    pub(super) fn pointer_is(&mut self, is_inside: bool) {
        if std::mem::replace(&mut self.is_inside, is_inside) != is_inside {
            self.tell(&Update::Pointer { is_inside });
        }
    }

    /// Whether the person may well have just clicked in a card: the pointer is on one, and it has
    /// been there for long enough to be aimed at. The page may go into the field it was left in by
    /// itself as the window comes back on screen.
    pub(super) fn may_be_clicked(&self, pointer: Option<Point>, at: Instant) -> bool {
        let cards = self.cards_on_screen(self.showing).unwrap_or_default();
        let is_on_card = pointer.is_some_and(|point| cards.iter().any(|card| card.contains(point)));
        is_on_card && self.stage.is_settled(at)
    }

    pub(super) fn wants_keyboard(&mut self, is_wanted: bool) {
        self.keyboard.want(is_wanted);
    }

    /// Whether the window has the keyboard; whether it is to go back.
    pub(super) fn keyboard_seen(&mut self, is_here: bool, is_pressed: bool) -> bool {
        let Seen { news, gives_back } = self.keyboard.look(is_here, is_pressed);
        if let Some(has_it) = news {
            self.tell(&Update::Keyboard { has_it });
        }
        gives_back
    }

    /// Whether the page may ask the background service for `call`.
    pub(super) fn check(&self, call: &Call, is_operated: bool, at: Instant) -> Result<(), Refusal> {
        let now = gate::Now {
            is_operated,
            is_settled: self.stage.is_settled(at),
        };
        gate::check(call, &self.list.get().notices, now)
    }

    /// The window could not be made, or is gone without having been closed here.
    pub(super) fn window_lost(&mut self, at: Instant) {
        if self.life.is_there() {
            tracing::warn!("the notice window went away by itself");
            self.life.failed(at);
        }
        self.forget_page();
        self.stage.gone();
    }

    pub(super) fn is_shown(&self) -> bool {
        self.stage.frame().is_some()
    }
}

#[cfg(test)]
mod tests {
    use std::sync::{Arc, Mutex};

    use cm_proto::DeskNotice;
    use serde_json::{Value, json};

    use super::*;
    use crate::notice_window::list::tests::{listed, notice};
    use crate::on_top::geometry::tests::rect;

    /// A page that keeps what it hears.
    #[derive(Clone, Default)]
    struct Page(Arc<Mutex<Vec<Value>>>);

    impl Page {
        fn channel(&self) -> Channel<InvokeResponseBody> {
            let heard = Arc::clone(&self.0);
            Channel::new(move |body| {
                let InvokeResponseBody::Json(json) = body else {
                    panic!("not text")
                };
                heard
                    .lock()
                    .unwrap()
                    .push(serde_json::from_str(&json).unwrap());
                Ok(())
            })
        }

        /// What it heard since it was last asked, by kind.
        fn heard(&self) -> Vec<Value> {
            std::mem::take(&mut *self.0.lock().unwrap())
        }

        fn kinds(&self) -> Vec<String> {
            let heard = self.heard();
            heard
                .iter()
                .map(|one| one["kind"].as_str().unwrap().to_owned())
                .collect()
        }
    }

    fn some(ids: &[&str]) -> Vec<DeskNotice> {
        ids.iter().map(|id| notice(id, json!({}))).collect()
    }

    fn spot() -> Spot {
        Spot {
            frame: rect(1108.0, 342.0, 404.0, 566.0),
            scale: 1.0,
        }
    }

    fn around() -> Around {
        Around {
            spot: Some(spot()),
            ..Around::default()
        }
    }

    fn later(at: Instant, seconds: f64) -> Instant {
        at + Duration::from_secs_f64(seconds)
    }

    const CARD: Rect = Rect {
        x: 28.0,
        y: 420.0,
        width: 360.0,
        height: 130.0,
    };

    /// A desk with a card on screen, its page hearing it.
    fn showing(at: Instant) -> (Desk, Page) {
        let mut desk = Desk::default();
        desk.connected(Some(listed("a", 1, some(&["one"]))));
        assert_eq!(desk.round(&around(), at).deed, Some(Deed::Make));
        let page = Page::default();
        desk.attach(page.channel());
        desk.drawn(vec![CARD]);
        let made = Around {
            has_window: true,
            ..around()
        };
        let round = desk.round(&made, at);
        assert_eq!(round.step, Some(Step::Appear(spot().frame)));
        let shape = round.shape.unwrap();
        assert_eq!(shape, [rect(0.0, 392.0, 404.0, 174.0)]);
        assert_eq!(desk.stepped(round.step.unwrap()), Some(1));
        page.heard();
        (desk, page)
    }

    fn made() -> Around {
        Around {
            has_window: true,
            found: Some(spot().frame),
            ..around()
        }
    }

    #[test]
    fn a_card_brings_the_window_and_its_page_up() {
        let at = Instant::now();
        let mut desk = Desk::default();
        assert_eq!(desk.round(&around(), at), Round::default(), "no daemon yet");
        desk.connected(Some(listed("a", 1, Vec::new())));
        assert_eq!(
            desk.round(&around(), at),
            Round::default(),
            "nothing to say"
        );
        assert!(!desk.needs_looks());

        desk.take(listed("a", 2, some(&["one"])));
        assert_eq!(desk.round(&around(), at).deed, Some(Deed::Make));
        assert!(desk.expects_window() && desk.needs_looks());
        let page = Page::default();
        desk.attach(page.channel());
        let state = page.heard().remove(0);
        assert_eq!(state["kind"], "state");
        assert_eq!(state["connected"], true);
        assert_eq!(state["isShown"], false);
        assert_eq!(state["notices"]["notices"][0]["id"], "one");

        // The page has drawn nothing yet.
        assert_eq!(desk.round(&made(), at).step, None);
        desk.drawn(vec![CARD]);
        assert_eq!(
            desk.round(&made(), at).step,
            Some(Step::Appear(spot().frame))
        );
        assert_eq!(desk.stepped(Step::Appear(spot().frame)), Some(1));
        assert_eq!(page.kinds(), ["screen"]);
        assert!(desk.is_shown());
        assert_eq!(desk.round(&made(), at), Round::default());
        assert_eq!(
            desk.cards_on_screen(1).unwrap(),
            [rect(1136.0, 762.0, 360.0, 130.0)]
        );
    }

    #[test]
    fn hears_of_the_lists_in_order_and_once() {
        let (mut desk, page) = showing(Instant::now());
        desk.take(listed("a", 3, some(&["one", "two"])));
        desk.take(listed("a", 2, some(&["two"])));
        let heard = page.heard();
        assert_eq!(heard.len(), 1);
        assert_eq!(heard[0]["kind"], "notices");
        assert_eq!(heard[0]["notices"]["notices"].as_array().unwrap().len(), 2);
    }

    #[test]
    fn leaves_when_the_last_card_does_and_forgets_whose_showing_it_was() {
        let at = Instant::now();
        let (mut desk, page) = showing(at);
        desk.take(listed("a", 2, Vec::new()));
        desk.drawn(Vec::new());
        let round = desk.round(&made(), at);
        assert_eq!(round.step, Some(Step::Leave));
        assert_eq!(round.shape, None);
        assert_eq!(desk.stepped(Step::Leave), None);
        assert_eq!(page.kinds(), ["notices", "screen"]);
        assert_eq!(desk.cards_on_screen(1), None);
        assert!(!desk.is_showing(1));
        // The page is kept for a while.
        assert_eq!(desk.round(&made(), later(at, 59.0)).deed, None);
        assert_eq!(desk.round(&made(), later(at, 60.0)).deed, Some(Deed::Close));
        assert!(!desk.needs_looks());
    }

    #[test]
    fn stays_for_a_card_the_page_keeps_after_its_notice_went() {
        let at = Instant::now();
        let (mut desk, _page) = showing(at);
        desk.take(listed("a", 2, Vec::new()));
        assert_eq!(desk.round(&made(), at), Round::default());
        assert_eq!(desk.round(&made(), later(at, 200.0)), Round::default());
        desk.drawn(Vec::new());
        let round = desk.round(&made(), later(at, 201.0));
        assert_eq!((round.deed, round.step), (None, Some(Step::Leave)));
        desk.stepped(Step::Leave);
        assert_eq!(desk.round(&made(), later(at, 260.0)).deed, None);
        assert_eq!(
            desk.round(&made(), later(at, 261.0)).deed,
            Some(Deed::Close)
        );
    }

    #[test]
    fn is_put_away_while_nobody_would_see_it_and_comes_back() {
        let at = Instant::now();
        for held in [
            Around {
                is_away: true,
                ..made()
            },
            Around {
                is_asking: true,
                ..made()
            },
        ] {
            let (mut desk, page) = showing(at);
            assert_eq!(desk.round(&held, at).step, Some(Step::Leave));
            desk.stepped(Step::Leave);
            assert_eq!(desk.round(&held, later(at, 200.0)).deed, None, "it is kept");
            assert_eq!(
                desk.round(&made(), later(at, 201.0)).step,
                Some(Step::Appear(spot().frame))
            );
            assert_eq!(desk.stepped(Step::Appear(spot().frame)), Some(3));
            assert_eq!(page.kinds(), ["screen", "screen"]);
        }
    }

    #[test]
    fn a_new_page_waits_while_nobody_would_see_it() {
        let mut desk = Desk::default();
        desk.connected(Some(listed("a", 1, some(&["one"]))));
        let away = Around {
            is_away: true,
            ..around()
        };
        assert_eq!(desk.round(&away, Instant::now()).deed, None);
        let no_screen = Around::default();
        assert_eq!(desk.round(&no_screen, Instant::now()).deed, None);
        assert_eq!(desk.round(&around(), Instant::now()).deed, Some(Deed::Make));
    }

    #[test]
    fn goes_once_the_background_service_has_been_away_for_a_while() {
        let at = Instant::now();
        let (mut desk, page) = showing(at);
        desk.disconnected(at);
        desk.disconnected(later(at, 1.0));
        assert_eq!(page.kinds(), ["connection"]);
        assert_eq!(desk.round(&made(), later(at, 14.0)).step, None);
        assert_eq!(desk.round(&made(), later(at, 15.0)).step, Some(Step::Leave));
        desk.stepped(Step::Leave);
        page.heard();
        // Another run of it.
        desk.connected(Some(listed("b", 1, some(&["one"]))));
        let heard = page.heard();
        assert_eq!(heard.len(), 1, "everything at once");
        assert_eq!(heard[0]["kind"], "state");
        assert_eq!(heard[0]["notices"]["epoch"], "b");
        assert_eq!(
            desk.round(&made(), later(at, 16.0)).step,
            Some(Step::Appear(spot().frame))
        );
        // One that cannot say has none.
        desk.connected(None);
        desk.drawn(Vec::new());
        assert_eq!(desk.round(&made(), later(at, 17.0)).step, Some(Step::Leave));
    }

    #[test]
    fn rings_once_for_a_new_card_when_it_shows() {
        let at = Instant::now();
        let preferences = |sound: bool| {
            let mut preferences = Preferences::default();
            preferences.notices.sound = sound;
            preferences
        };
        let (mut desk, _page) = showing(at);
        assert!(
            !desk.round(&made(), at).rings,
            "the first card came silently"
        );
        desk.follow_preferences(&preferences(true));
        desk.take(listed("a", 2, some(&["one", "two"])));
        assert!(desk.round(&made(), at).rings);
        assert!(!desk.round(&made(), at).rings);
        desk.take(listed("a", 3, some(&["two"])));
        assert!(!desk.round(&made(), at).rings, "one left");
        desk.follow_preferences(&preferences(false));
        desk.take(listed("a", 4, some(&["three"])));
        assert!(!desk.round(&made(), at).rings);
        // Not even later, when it is wanted again.
        desk.follow_preferences(&preferences(true));
        assert!(!desk.round(&made(), at).rings);
    }

    #[test]
    fn the_shape_follows_the_cards_and_the_scale() {
        let at = Instant::now();
        let (mut desk, _page) = showing(at);
        assert_eq!(desk.round(&made(), at).shape, None);
        desk.drawn(vec![rect(28.0, 300.0, 360.0, 60.0), CARD]);
        assert_eq!(
            desk.round(&made(), at).shape.unwrap(),
            [
                rect(0.0, 272.0, 404.0, 116.0),
                rect(0.0, 392.0, 404.0, 174.0)
            ]
        );
        let larger = Around {
            spot: Some(Spot {
                frame: rect(2000.0, 200.0, 606.0, 849.0),
                scale: 1.5,
            }),
            ..made()
        };
        let round = desk.round(&larger, at);
        assert_eq!(round.step, Some(Step::Move(larger.spot.unwrap().frame)));
        assert_eq!(
            round.shape.unwrap()[1],
            rect(0.0, 588.0, 606.0, 261.0),
            "the shape is there before the window moves"
        );
    }

    #[test]
    fn the_page_hears_of_the_pointer_and_the_keyboard_when_they_change() {
        let (mut desk, page) = showing(Instant::now());
        desk.pointer_is(false);
        desk.pointer_is(true);
        desk.pointer_is(true);
        desk.wants_keyboard(true);
        assert!(!desk.keyboard_seen(true, false));
        assert!(!desk.keyboard_seen(true, false));
        assert!(!desk.keyboard_seen(false, false));
        assert!(desk.keyboard_seen(true, false), "nobody wants it any more");
        let heard = page.heard();
        assert_eq!(
            heard,
            [
                json!({"kind": "pointer", "isInside": true}),
                json!({"kind": "keyboard", "hasIt": true}),
                json!({"kind": "keyboard", "hasIt": false}),
                json!({"kind": "keyboard", "hasIt": true}),
            ]
        );
        desk.stepped(Step::Leave);
        let heard = page.heard();
        assert_eq!(
            heard,
            [
                json!({"kind": "screen", "isShown": false}),
                json!({"kind": "pointer", "isInside": false}),
                json!({"kind": "keyboard", "hasIt": false}),
            ]
        );
    }

    #[test]
    fn a_click_is_on_a_card_that_has_stood_there_for_a_while() {
        let start = Instant::now();
        let (mut desk, _page) = showing(start);
        let point = |x: f64, y: f64| Some(Point { x, y });
        // The card is at (1136, 762), 360 by 130.
        let on_card = point(1200.0, 800.0);
        assert!(
            !desk.may_be_clicked(on_card, later(start, 0.5)),
            "it came up"
        );
        let at = later(start, 0.6);
        assert!(desk.may_be_clicked(on_card, at));
        assert!(!desk.may_be_clicked(point(1200.0, 500.0), at), "beside it");
        assert!(!desk.may_be_clicked(point(1000.0, 800.0), at));
        assert!(!desk.may_be_clicked(None, at));

        // Put away while the screen was locked, it comes back under a pointer that stayed there.
        let locked = Around {
            is_away: true,
            ..made()
        };
        let step = desk.round(&locked, later(start, 1.0)).step.unwrap();
        desk.stepped(step);
        assert!(!desk.may_be_clicked(on_card, later(start, 2.0)), "it left");
        let step = desk.round(&made(), later(start, 3.0)).step.unwrap();
        desk.stepped(step);
        assert!(!desk.may_be_clicked(on_card, later(start, 3.1)));
        assert!(desk.may_be_clicked(on_card, later(start, 3.6)));
    }

    #[test]
    fn a_page_that_loads_again_draws_everything_anew() {
        let at = Instant::now();
        let (mut desk, page) = showing(at);
        desk.page_started(at);
        desk.pointer_is(true);
        assert!(page.heard().is_empty(), "nobody listens");
        assert_eq!(desk.round(&made(), at).step, Some(Step::Leave));
        desk.stepped(Step::Leave);
        let again = Page::default();
        desk.attach(again.channel());
        assert_eq!(again.kinds(), ["state"]);
        desk.drawn(vec![CARD]);
        let round = desk.round(&made(), at);
        assert_eq!(round.step, Some(Step::Appear(spot().frame)));
        assert!(round.shape.is_some());
    }

    #[test]
    fn a_window_that_goes_by_itself_comes_back_after_a_pause() {
        let at = Instant::now();
        let (mut desk, _page) = showing(at);
        desk.window_lost(at);
        assert!(!desk.is_shown());
        let without = around();
        assert_eq!(desk.round(&without, later(at, 29.0)).deed, None);
        assert_eq!(desk.round(&without, later(at, 30.0)).deed, Some(Deed::Make));
        // Closed here, it is gone for good.
        let mut desk = Desk::default();
        desk.window_lost(at);
        assert!(!desk.needs_looks());
    }

    #[test]
    fn a_yes_waits_until_the_cards_stand_still() {
        let at = Instant::now();
        let (mut desk, _page) = showing(at);
        let answer = json!({"kind": "crewApproval", "task": "t1", "question": "q1"});
        let approval = notice("one", json!({"answer": answer, "canAllow": true}));
        desk.take(listed("a", 2, vec![approval]));
        let yes = |desk: &Desk, is_operated: bool, at: Instant| {
            let params = json!({"task": "t1", "question": "q1", "approve": true});
            let call = Call::decode("crew.approve", params).unwrap();
            desk.check(&call, is_operated, at)
        };
        assert_eq!(yes(&desk, false, later(at, 0.5)), Err(Refusal::TooSoon));
        assert_eq!(yes(&desk, false, later(at, 0.6)), Ok(()));
        assert_eq!(yes(&desk, true, later(at, 0.6)), Err(Refusal::Operated));
        let elsewhere = Around {
            spot: Some(Spot {
                frame: rect(100.0, 342.0, 404.0, 566.0),
                scale: 1.0,
            }),
            ..made()
        };
        desk.round(&elsewhere, later(at, 1.0));
        assert_eq!(yes(&desk, false, later(at, 1.5)), Err(Refusal::TooSoon));
        assert_eq!(yes(&desk, false, later(at, 1.6)), Ok(()));
    }
}
