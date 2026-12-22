//! Where the pointer is as to the cards. The page cannot tell by itself while another app has
//! the keyboard, and on macOS the window takes clicks only while the pointer is over a card, so
//! somebody has to look: often while it is close, seldom while it is far.

use std::time::Duration;

use crate::on_top::geometry::{Point, Rect};

/// The longest the pointer may be over a card unnoticed.
const NEAR: f64 = 0.033;
const FAR: f64 = 0.25;
/// Faster than a hand moves it, in screen units a second.
const FASTEST: f64 = 4000.0;

/// `cards`, in the page's pixels, where they are on a screen that has the page at `page`.
pub(super) fn on_screen(cards: &[Rect], page: Rect, scale: f64) -> Vec<Rect> {
    let placed = |card: &Rect| Rect {
        x: page.x + card.x * scale,
        y: page.y + card.y * scale,
        width: card.width * scale,
        height: card.height * scale,
    };
    cards.iter().map(placed).collect()
}

/// How long the pointer needs at least to reach the nearest of `cards`.
pub(super) fn pause(cards: &[Rect], pointer: Option<Point>) -> Duration {
    let away = pointer.map_or(f64::INFINITY, |pointer| {
        let distances = cards.iter().map(|card| card.distance_to(pointer));
        distances.fold(f64::INFINITY, f64::min)
    });
    Duration::from_secs_f64((away / FASTEST).clamp(NEAR, FAR))
}

/// Whether the window takes clicks. It lets them through beside its cards, but for one look
/// after the pointer has left them: until then the page hears that it is gone. With a button
/// down, what began on a card also ends there.
#[derive(Debug, Default)]
pub(super) struct Clicks {
    are_taken: bool,
    was_over: bool,
}

impl Clicks {
    /// Whether it is to take them from now on, when that changes.
    pub(super) fn look(&mut self, is_over: bool, is_pressed: bool) -> Option<bool> {
        let takes = is_over || (self.are_taken && (self.was_over || is_pressed));
        self.was_over = is_over;
        (std::mem::replace(&mut self.are_taken, takes) != takes).then_some(takes)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::on_top::geometry::tests::rect;

    #[test]
    fn cards_are_where_the_page_draws_them() {
        let page = rect(1000.0, 500.0, 606.0, 900.0);
        let cards = [rect(28.0, 300.0, 360.0, 120.0)];
        assert_eq!(
            on_screen(&cards, page, 1.5),
            [rect(1042.0, 950.0, 540.0, 180.0)]
        );
        assert!(on_screen(&[], page, 1.0).is_empty());
    }

    #[test]
    fn looks_as_soon_as_the_pointer_could_be_over_a_card() {
        let cards = [
            rect(1000.0, 600.0, 360.0, 120.0),
            rect(1000.0, 740.0, 360.0, 120.0),
        ];
        let at = |x: f64, y: f64| pause(&cards, Some(Point { x, y })).as_millis();
        assert_eq!(at(1100.0, 650.0), 33);
        assert_eq!(at(990.0, 730.0), 33);
        assert_eq!(at(600.0, 650.0), 100);
        assert_eq!(at(0.0, 0.0), 250);
        assert_eq!(pause(&cards, None).as_millis(), 250);
        assert_eq!(pause(&[], Some(Point { x: 0.0, y: 0.0 })).as_millis(), 250);
    }

    #[test]
    fn takes_clicks_over_a_card_and_one_look_longer() {
        let mut clicks = Clicks::default();
        assert_eq!(clicks.look(false, false), None);
        assert_eq!(clicks.look(true, false), Some(true));
        assert_eq!(clicks.look(true, false), None);
        assert_eq!(clicks.look(false, false), None);
        assert_eq!(clicks.look(false, false), Some(false));
        // Back in between: it never stopped.
        clicks.look(true, false);
        assert_eq!(clicks.look(false, false), None);
        assert_eq!(clicks.look(true, false), None);
    }

    #[test]
    fn a_press_that_began_on_a_card_ends_there() {
        let mut clicks = Clicks::default();
        clicks.look(true, true);
        for _ in 0..5 {
            assert_eq!(clicks.look(false, true), None);
        }
        assert_eq!(clicks.look(false, false), Some(false));
        // One that began elsewhere stays there.
        assert_eq!(clicks.look(false, true), None);
    }
}
