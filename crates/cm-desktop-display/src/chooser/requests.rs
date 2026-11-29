//! The folder chooser that is open: one at a time, numbered in increasing order, answered
//! once. `T` is how the call it came from is answered.

/// Listings running at once, as many as this computer waits for at once; a stuck mount must
/// not pile up threads.
pub(crate) const MAX_LISTING_WORKERS: usize = 8;

pub(crate) struct Open<T> {
    pub id: u32,
    /// The portal request's object path.
    pub handle: String,
    pub multiple: bool,
    pub reply: T,
    /// This computer answered; the chosen folders are being checked.
    pub is_answered: bool,
}

pub(crate) struct Requests<T> {
    last: u32,
    open: Option<Open<T>>,
    listings: usize,
}

impl<T> Default for Requests<T> {
    fn default() -> Self {
        Self {
            last: 0,
            open: None,
            listings: 0,
        }
    }
}

impl<T> Requests<T> {
    /// Opens a chooser and returns its number; hands `reply` back while another is open or
    /// the numbers ran out.
    pub fn begin(&mut self, handle: String, multiple: bool, reply: T) -> Result<u32, T> {
        if self.open.is_some() {
            return Err(reply);
        }
        let Some(id) = self.last.checked_add(1) else {
            return Err(reply);
        };
        self.last = id;
        self.open = Some(Open {
            id,
            handle,
            multiple,
            reply,
            is_answered: false,
        });
        Ok(id)
    }

    /// The app withdrew the chooser at `handle`.
    pub fn close(&mut self, handle: &str) -> Option<Open<T>> {
        if self.open.as_ref()?.handle != handle {
            return None;
        }
        self.open.take()
    }

    /// This computer answered `id`; only the first answer to the open chooser counts.
    /// Returns whether it may take more than one folder.
    pub fn answer(&mut self, id: u32) -> Option<bool> {
        let open = self.open.as_mut().filter(|open| open.id == id)?;
        if open.is_answered {
            return None;
        }
        open.is_answered = true;
        Some(open.multiple)
    }

    /// The checked answer to `id` is ready.
    pub fn finish(&mut self, id: u32) -> Option<Open<T>> {
        if self
            .open
            .as_ref()
            .is_some_and(|open| open.id == id && open.is_answered)
        {
            self.open.take()
        } else {
            None
        }
    }

    /// The session is ending.
    pub fn end(&mut self) -> Option<Open<T>> {
        self.open.take()
    }

    /// The chooser that may list Linux's folders: open and not yet answered.
    pub fn browsing(&self) -> Option<u32> {
        self.open
            .as_ref()
            .filter(|open| !open.is_answered)
            .map(|open| open.id)
    }

    /// Takes a listing slot; false while all are busy.
    pub fn start_listing(&mut self) -> bool {
        if self.listings >= MAX_LISTING_WORKERS {
            return false;
        }
        self.listings += 1;
        true
    }

    pub fn listing_done(&mut self) {
        self.listings = self.listings.saturating_sub(1);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn one_chooser_at_a_time_with_increasing_numbers() {
        let mut requests = Requests::default();
        assert_eq!(requests.begin("/r/1".into(), false, 'a'), Ok(1));
        assert_eq!(requests.begin("/r/2".into(), false, 'b'), Err('b'));
        assert_eq!(requests.close("/r/1").map(|open| open.reply), Some('a'));
        assert_eq!(requests.begin("/r/3".into(), true, 'c'), Ok(2));
        assert_eq!(requests.end().map(|open| open.id), Some(2));
        assert_eq!(requests.begin("/r/4".into(), false, 'd'), Ok(3));
    }

    #[test]
    fn numbers_never_wrap() {
        let mut requests = Requests {
            last: u32::MAX - 1,
            ..Requests::default()
        };
        assert_eq!(requests.begin("/r/1".into(), false, ()), Ok(u32::MAX));
        requests.end();
        assert_eq!(requests.begin("/r/2".into(), false, ()), Err(()));
    }

    #[test]
    fn closing_needs_the_same_handle() {
        let mut requests = Requests::default();
        requests.begin("/r/1".into(), false, ()).unwrap();
        assert!(requests.close("/r/other").is_none());
        assert!(requests.close("/r/1").is_some());
        assert!(requests.close("/r/1").is_none());
    }

    #[test]
    fn only_the_first_answer_to_the_open_chooser_counts() {
        let mut requests = Requests::default();
        let id = requests.begin("/r/1".into(), true, ()).unwrap();
        assert_eq!(requests.answer(id + 1), None);
        assert!(requests.finish(id).is_none(), "not answered yet");
        assert_eq!(requests.browsing(), Some(id));
        assert_eq!(requests.answer(id), Some(true));
        assert_eq!(requests.answer(id), None);
        assert_eq!(requests.browsing(), None, "no listings once answered");
        assert_eq!(requests.finish(id).map(|open| open.id), Some(id));
        assert!(requests.finish(id).is_none());
    }

    #[test]
    fn an_answer_for_a_withdrawn_chooser_is_dropped() {
        let mut requests = Requests::default();
        let id = requests.begin("/r/1".into(), false, ()).unwrap();
        assert_eq!(requests.answer(id), Some(false));
        assert!(requests.close("/r/1").is_some());
        let next = requests.begin("/r/2".into(), false, ()).unwrap();
        assert!(requests.finish(id).is_none());
        assert_eq!(requests.browsing(), Some(next));
    }

    #[test]
    fn listings_are_capped() {
        let mut requests = Requests::<()>::default();
        for _ in 0..MAX_LISTING_WORKERS {
            assert!(requests.start_listing());
        }
        assert!(!requests.start_listing());
        requests.listing_done();
        assert!(requests.start_listing());
    }
}
