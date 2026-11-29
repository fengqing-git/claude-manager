//! Main-thread work Linux causes for one toplevel, coalesced and paced: a title, the limits,
//! a size, the cursor, the caret and surface moves each cost the app's main thread a job, so
//! only the latest of each waits here and a budget lets them out. A burst from Linux then
//! changes the window once, and a flood can't stall the app.

use std::collections::BTreeSet;
use std::time::Duration;

use cm_desktop_wire::{CursorShape, WindowId};
use tokio::time::Instant;

use super::effects::{Native, PageMessage, Size};
use crate::desktop::bucket::Bucket;

/// Native window changes: ten in a row, then ten a second.
const NATIVE_BURST: u32 = 10;
const NATIVE_REFILL: Duration = Duration::from_millis(100);
/// Messages to the page: thirty in a row, then thirty a second.
const PAGE_BURST: u32 = 30;
const PAGE_REFILL: Duration = Duration::from_millis(33);

/// What the throttle lets out.
#[derive(Debug, PartialEq)]
pub(super) enum Released {
    Native(Native),
    Page(PageMessage),
    /// Send this surface's place and size as they are by then.
    Surface(WindowId),
}

#[derive(Debug)]
pub(super) struct Throttle {
    native: Bucket,
    page: Bucket,
    size: Option<Size>,
    limits: Option<(Option<Size>, Option<Size>)>,
    title: Option<String>,
    surfaces: BTreeSet<WindowId>,
    text_input: Option<PageMessage>,
    cursor: Option<CursorShape>,
}

impl Default for Throttle {
    fn default() -> Self {
        Self {
            native: Bucket::new(NATIVE_BURST, NATIVE_REFILL),
            page: Bucket::new(PAGE_BURST, PAGE_REFILL),
            size: None,
            limits: None,
            title: None,
            surfaces: BTreeSet::new(),
            text_input: None,
            cursor: None,
        }
    }
}

impl Throttle {
    pub(super) fn size(&mut self, size: Size) {
        self.size = Some(size);
    }

    pub(super) fn limits(&mut self, min: Option<Size>, max: Option<Size>) {
        self.limits = Some((min, max));
    }

    pub(super) fn title(&mut self, title: String) {
        self.title = Some(title);
    }

    pub(super) fn surface(&mut self, id: WindowId) {
        self.surfaces.insert(id);
    }

    pub(super) fn text_input(&mut self, message: PageMessage) {
        self.text_input = Some(message);
    }

    pub(super) fn cursor(&mut self, shape: CursorShape) {
        self.cursor = Some(shape);
    }

    /// A surface that closed has nothing left to send.
    pub(super) fn forget(&mut self, id: WindowId) {
        self.surfaces.remove(&id);
    }

    /// A native change that does not wait, such as a request Linux makes: spends from the same
    /// budget, or is refused.
    pub(super) fn spend_native(&mut self, now: Instant) -> bool {
        self.native.take(now)
    }

    /// The surfaces waiting, regardless of the budget: a frame or a close of the page needs
    /// them first, and those are paced by Linux waiting for this computer.
    pub(super) fn take_surfaces(&mut self) -> BTreeSet<WindowId> {
        std::mem::take(&mut self.surfaces)
    }

    /// Whatever the budgets let out now.
    pub(super) fn release(&mut self, now: Instant) -> Vec<Released> {
        let mut released = Vec::new();
        while self.has_native() && self.native.take(now) {
            let change = if let Some((width, height)) = self.size.take() {
                Native::Resize { width, height }
            } else if let Some((min, max)) = self.limits.take() {
                Native::Limits { min, max }
            } else if let Some(title) = self.title.take() {
                Native::Title(title)
            } else {
                break;
            };
            released.push(Released::Native(change));
        }
        while self.has_page() && self.page.take(now) {
            let message = if let Some(id) = self.surfaces.pop_first() {
                Released::Surface(id)
            } else if let Some(message) = self.text_input.take() {
                Released::Page(message)
            } else if let Some(shape) = self.cursor.take() {
                Released::Page(PageMessage::Cursor { shape })
            } else {
                break;
            };
            released.push(message);
        }
        released
    }

    /// When something waiting can go out; `None` with nothing waiting.
    pub(super) fn next_at(&mut self, now: Instant) -> Option<Instant> {
        let native = self.has_native().then(|| self.native.next_at(now));
        let page = self.has_page().then(|| self.page.next_at(now));
        match (native, page) {
            (Some(native), Some(page)) => Some(native.min(page)),
            (native, page) => native.or(page),
        }
    }

    fn has_native(&self) -> bool {
        self.size.is_some() || self.limits.is_some() || self.title.is_some()
    }

    fn has_page(&self) -> bool {
        !self.surfaces.is_empty() || self.text_input.is_some() || self.cursor.is_some()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test(start_paused = true)]
    async fn keeps_only_the_latest_of_each_change() {
        let mut throttle = Throttle::default();
        for index in 0..100 {
            throttle.title(format!("title {index}"));
            throttle.size((800 + index, 600));
            throttle.cursor(CursorShape::Pointer);
        }
        throttle.cursor(CursorShape::Text);
        assert_eq!(
            throttle.release(Instant::now()),
            [
                Released::Native(Native::Resize {
                    width: 899,
                    height: 600
                }),
                Released::Native(Native::Title("title 99".to_owned())),
                Released::Page(PageMessage::Cursor {
                    shape: CursorShape::Text
                }),
            ]
        );
        assert!(throttle.release(Instant::now()).is_empty());
        assert_eq!(throttle.next_at(Instant::now()), None);
    }

    #[tokio::test(start_paused = true)]
    async fn paces_a_flood_to_its_budget() {
        let mut throttle = Throttle::default();
        let mut released = 0;
        // A second of Linux renaming the window a thousand times.
        for _ in 0..1000 {
            throttle.title("again".to_owned());
            released += throttle.release(Instant::now()).len();
            tokio::time::advance(Duration::from_millis(1)).await;
        }
        let most = NATIVE_BURST as usize + 1000 / NATIVE_REFILL.as_millis() as usize + 1;
        assert!(released <= most, "{released} native changes in a second");
        assert!(released >= NATIVE_BURST as usize);
        assert!(
            throttle.spend_native(Instant::now()) || throttle.next_at(Instant::now()).is_some()
        );
    }

    #[tokio::test(start_paused = true)]
    async fn says_when_waiting_changes_can_go() {
        let mut throttle = Throttle::default();
        for _ in 0..NATIVE_BURST {
            assert!(throttle.spend_native(Instant::now()));
        }
        throttle.title("later".to_owned());
        assert!(throttle.release(Instant::now()).is_empty());
        let at = throttle.next_at(Instant::now()).unwrap();
        assert!(at > Instant::now());
        tokio::time::advance(at - Instant::now()).await;
        assert_eq!(
            throttle.release(Instant::now()),
            [Released::Native(Native::Title("later".to_owned()))]
        );
    }
}
