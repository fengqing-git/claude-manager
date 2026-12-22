//! Whether the notice window has the keyboard. It has it only for as long as the page wants it,
//! which is while the person writes in one of its fields; then the program they were in has it
//! again.

/// What to do about the program that has the keyboard, having looked which one that is.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub(super) struct Seen {
    /// Whether the window has the keyboard, when that is new.
    pub(super) news: Option<bool>,
    /// The window has it and nobody wanted that: it goes back.
    pub(super) gives_back: bool,
}

#[derive(Debug, Default)]
pub(super) struct Keyboard {
    is_wanted: bool,
    is_here: bool,
}

impl Keyboard {
    /// The person went into a field, or is done there.
    pub(super) fn want(&mut self, is_wanted: bool) {
        self.is_wanted = is_wanted;
    }

    /// Whether the window has the keyboard was looked up. A click takes it there on Windows,
    /// whatever was clicked, and it goes back once no button is down, so that the click arrives.
    pub(super) fn look(&mut self, is_here: bool, is_pressed: bool) -> Seen {
        let is_new = std::mem::replace(&mut self.is_here, is_here) != is_here;
        if is_new && !is_here {
            // The person went on elsewhere.
            self.is_wanted = false;
        }
        Seen {
            news: is_new.then_some(is_here),
            gives_back: is_here && !self.is_wanted && !is_pressed,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const NOTHING: Seen = Seen {
        news: None,
        gives_back: false,
    };

    #[test]
    fn a_click_on_a_card_gives_the_keyboard_back_once_it_is_over() {
        let mut keyboard = Keyboard::default();
        assert_eq!(keyboard.look(false, false), NOTHING);
        let taken = Seen {
            news: Some(true),
            gives_back: false,
        };
        assert_eq!(keyboard.look(true, true), taken);
        assert_eq!(keyboard.look(true, true), NOTHING);
        let over = Seen {
            news: None,
            gives_back: true,
        };
        assert_eq!(keyboard.look(true, false), over);
        // Until it has gone back, as often as it takes.
        assert_eq!(keyboard.look(true, false), over);
        let back = Seen {
            news: Some(false),
            gives_back: false,
        };
        assert_eq!(keyboard.look(false, false), back);
        assert!(!keyboard.is_here);
    }

    #[test]
    fn a_field_keeps_it_until_the_page_or_the_person_is_done() {
        let mut keyboard = Keyboard::default();
        keyboard.want(true);
        assert!(!keyboard.look(true, false).gives_back);
        assert!(keyboard.is_here);
        assert_eq!(keyboard.look(true, false), NOTHING);
        keyboard.want(false);
        assert!(keyboard.look(true, false).gives_back);

        // Another program was clicked: coming back is another matter.
        keyboard.want(true);
        assert_eq!(keyboard.look(false, true).news, Some(false));
        assert!(keyboard.look(true, false).gives_back);
    }
}
