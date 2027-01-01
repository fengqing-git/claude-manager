//! Notes in the log what a list was read without: an entry a later version writes, or a broken one,
//! which would otherwise be missing from the window without a word.

use std::collections::HashMap;
use std::sync::{Mutex, PoisonError};

/// How many each method last left out: the same is not said again with every answer.
#[derive(Default)]
pub(crate) struct LeftOut(Mutex<HashMap<&'static str, usize>>);

impl LeftOut {
    /// What `read` gives of what `method` answered or sent.
    pub(crate) fn note<T>(&self, method: &'static str, read: impl FnOnce() -> T) -> T {
        let (value, count) = cm_proto::counting_left_out(read);
        if self.is_news(method, count) {
            tracing::warn!(method, count, "left out entries this version cannot read");
        }
        value
    }

    fn is_news(&self, method: &'static str, count: usize) -> bool {
        let mut last = self.0.lock().unwrap_or_else(PoisonError::into_inner);
        count > 0 && last.insert(method, count) != Some(count)
    }
}

#[cfg(test)]
mod tests {
    use cm_proto::method::{ChatHostList, Method};
    use serde_json::json;

    use super::*;

    #[test]
    fn what_an_answer_is_read_without_is_noted_once() {
        let left_out = LeftOut::default();
        let read = || ChatHostList::read(json!([{"id": 1}, {"id": 2}])).unwrap();
        assert!(left_out.note(ChatHostList::NAME, read).is_empty());
        assert!(!left_out.is_news(ChatHostList::NAME, 2));
        assert!(left_out.is_news(ChatHostList::NAME, 1));
        assert!(left_out.is_news("conversations.index", 1));
        assert!(!left_out.is_news("deskNotice.list", 0));
    }
}
