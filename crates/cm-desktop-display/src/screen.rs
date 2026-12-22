//! The screen: apps are told of all of it, while new windows and menus keep to its work area.
//! Pages allowed to place windows on any screen read its names, so those say nothing of this
//! program.

use cm_desktop_wire::{MAX_BUFFER_SIDE, WorkArea};

use crate::window_size;

pub(crate) const NAME: &str = "Display-1";
pub(crate) const DESCRIPTION: &str = "Display";
/// What compositors say of a screen they know nothing about.
pub(crate) const MAKE: &str = "Unknown";
pub(crate) const MODEL: &str = "Unknown";

/// Logical pixels, width by height.
type Size = (i32, i32);

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Screen {
    size: Size,
    work_area: Size,
}

impl Screen {
    /// Apps from before work areas send none: what they give as the screen is that part of it.
    pub fn new(width: u32, height: u32, work_area: Option<WorkArea>) -> Self {
        let max = MAX_BUFFER_SIDE as i32;
        let size = (side(width, max), side(height, max));
        let work_area = work_area.map_or(size, |area| {
            (side(area.width, size.0), side(area.height, size.1))
        });
        Self { size, work_area }
    }

    /// All of it, as apps hear of it.
    pub fn size(&self) -> Size {
        self.size
    }

    /// The part without the menu bar, the Dock or the taskbar.
    pub fn work_area(&self) -> Size {
        self.work_area
    }

    /// The size a window that was `remembered` this large opens at.
    pub fn fit(&self, remembered: Size) -> Size {
        window_size::fit(remembered, self.work_area)
    }
}

fn side(pixels: u32, max: i32) -> i32 {
    i32::try_from(pixels).map_or(max, |pixels| pixels.clamp(1, max))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn screen(work_area: Option<(u32, u32)>) -> Screen {
        let work_area = work_area.map(|(width, height)| WorkArea { width, height });
        Screen::new(1440, 900, work_area)
    }

    #[test]
    fn the_names_pages_read_say_nothing_of_this_program() {
        for name in [NAME, DESCRIPTION, MAKE, MODEL] {
            assert!(!name.trim().is_empty());
            let lowercase = name.to_lowercase();
            for word in ["cm", "claude", "manager", "anthropic"] {
                assert!(!lowercase.contains(word), "{name:?} says {word:?}");
            }
        }
    }

    #[test]
    fn apps_hear_of_the_whole_screen_whatever_its_work_area() {
        assert_eq!(screen(None).size(), (1440, 900));
        assert_eq!(screen(Some((1440, 794))).size(), (1440, 900));
        assert_eq!(screen(Some((0, 0))).size(), (1440, 900));
    }

    #[test]
    fn without_a_work_area_the_whole_screen_is_one() {
        assert_eq!(screen(None).work_area(), (1440, 900));
    }

    #[test]
    fn a_work_area_is_neither_empty_nor_larger_than_the_screen() {
        for (sent, kept) in [
            ((1440, 794), (1440, 794)),
            ((1360, 900), (1360, 900)),
            ((0, 0), (1, 1)),
            ((0, 794), (1, 794)),
            ((1441, 901), (1440, 900)),
            ((u32::MAX, u32::MAX), (1440, 900)),
        ] {
            assert_eq!(screen(Some(sent)).work_area(), kept, "{sent:?}");
        }
    }

    #[test]
    fn a_screen_is_neither_empty_nor_larger_than_any_buffer() {
        let max = MAX_BUFFER_SIDE as i32;
        for (sent, kept) in [(0, 1), (MAX_BUFFER_SIDE + 1, max), (u32::MAX, max)] {
            let screen = Screen::new(sent, sent, None);
            assert_eq!(screen.size(), (kept, kept));
            assert_eq!(screen.work_area(), (kept, kept));
        }
    }

    #[test]
    fn a_remembered_window_opens_within_the_work_area_not_the_whole_screen() {
        assert_eq!(screen(Some((1440, 794))).fit((1440, 900)), (1440, 794));
        assert_eq!(screen(Some((1360, 900))).fit((1440, 900)), (1360, 900));
        assert_eq!(screen(Some((1440, 794))).fit((1224, 700)), (1224, 700));
        // From an app that sends no work area, as before.
        assert_eq!(screen(None).fit((2000, 1500)), (1440, 900));
    }
}
