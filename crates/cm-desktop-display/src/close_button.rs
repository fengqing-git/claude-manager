//! Clicks on the button that closes a window, where the app draws it itself (Windows): to this
//! computer it is a click like any other, and the app may take the window away without quitting.
//! Where this computer draws the buttons (Mac), closing is a request of its own, and that corner
//! is the app's own content.

use cm_desktop_wire::WindowId;

use crate::args::Buttons;

/// `BTN_LEFT`.
const LEFT: u32 = 0x110;
/// The corner that holds the last of `:minimize,maximize,close` (`linux::app`), in logical
/// pixels: the button with room around it.
const WIDTH: f64 = 64.0;
const HEIGHT: f64 = 48.0;

#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct Pointer {
    pub window: WindowId,
    /// From the window's top left corner, in logical pixels.
    pub x: f64,
    pub y: f64,
}

#[derive(Debug)]
pub(crate) struct CloseButton {
    is_drawn: bool,
    pointer: Option<Pointer>,
    /// The window whose button was pressed and not let go of yet.
    pressed: Option<WindowId>,
}

impl CloseButton {
    pub fn new(buttons: Buttons) -> Self {
        Self {
            is_drawn: buttons == Buttons::Default,
            pointer: None,
            pressed: None,
        }
    }

    pub fn moved(&mut self, pointer: Pointer) {
        self.pointer = Some(pointer);
    }

    /// Whether the person just clicked the button of `window`, which is `width` wide.
    pub fn is_clicked(
        &mut self,
        window: WindowId,
        width: i32,
        (button, is_pressed): (u32, bool),
    ) -> bool {
        if !self.is_drawn || button != LEFT {
            return false;
        }
        let is_on_it = self
            .pointer
            .is_some_and(|pointer| pointer.window == window && is_in_corner(&pointer, width));
        if is_pressed {
            self.pressed = is_on_it.then_some(window);
            return false;
        }
        self.pressed.take() == Some(window) && is_on_it
    }
}

fn is_in_corner(pointer: &Pointer, width: i32) -> bool {
    let from_right = f64::from(width) - pointer.x;
    (0.0..=WIDTH).contains(&from_right) && (0.0..=HEIGHT).contains(&pointer.y)
}

#[cfg(test)]
mod tests {
    use super::*;

    const RIGHT: u32 = 0x111;
    const WINDOW_WIDTH: i32 = 1200;
    const ON_IT: (f64, f64) = (1180.0, 18.0);

    fn click(button: &mut CloseButton, window: WindowId, which: u32) -> bool {
        assert!(!button.is_clicked(window, WINDOW_WIDTH, (which, true)));
        button.is_clicked(window, WINDOW_WIDTH, (which, false))
    }

    fn at(window: WindowId, (x, y): (f64, f64)) -> Pointer {
        Pointer { window, x, y }
    }

    #[test]
    fn a_click_in_the_corner_is_on_the_button_that_closes() {
        let mut button = CloseButton::new(Buttons::Default);
        for on_it in [ON_IT, (1200.0, 0.0), (1199.5, 0.0), (1140.0, 44.0)] {
            button.moved(at(1, on_it));
            assert!(click(&mut button, 1, LEFT), "{on_it:?}");
        }
        for beside in [(600.0, 18.0), (1090.0, 18.0), (1180.0, 60.0), (20.0, 18.0)] {
            button.moved(at(1, beside));
            assert!(!click(&mut button, 1, LEFT), "{beside:?}");
        }
    }

    #[test]
    fn only_a_whole_click_of_the_left_button_in_that_window_counts() {
        let mut button = CloseButton::new(Buttons::Default);
        assert!(!click(&mut button, 1, LEFT), "nobody knows where");
        button.moved(at(1, ON_IT));
        assert!(!click(&mut button, 1, RIGHT));
        assert!(!click(&mut button, 2, LEFT), "the pointer is in another");

        // Pressed on it and let go of elsewhere, and the other way round.
        button.is_clicked(1, WINDOW_WIDTH, (LEFT, true));
        button.moved(at(1, (600.0, 300.0)));
        assert!(!button.is_clicked(1, WINDOW_WIDTH, (LEFT, false)));
        button.is_clicked(1, WINDOW_WIDTH, (LEFT, true));
        button.moved(at(1, ON_IT));
        assert!(!button.is_clicked(1, WINDOW_WIDTH, (LEFT, false)));
        assert!(click(&mut button, 1, LEFT));
    }

    #[test]
    fn where_this_computer_draws_the_buttons_the_corner_is_the_apps_own() {
        let mut button = CloseButton::new(Buttons::Hidden);
        button.moved(at(1, ON_IT));
        assert!(!click(&mut button, 1, LEFT));
    }
}
