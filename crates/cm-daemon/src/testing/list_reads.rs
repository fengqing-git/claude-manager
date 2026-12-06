//! How often the conversation lists read what they are made of, for measuring what a phone
//! costs the computer.

use std::sync::atomic::{AtomicU64, Ordering};

/// What the conversation lists read since the process started.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct ListReads {
    /// Lists of an account's conversations built, for any reader.
    pub builds: u64,
    /// Builds on this computer that listed and looked over its folders again.
    pub folder_reads: u64,
    /// Records opened to read them, or what was added to them.
    pub records: u64,
    /// Accounts' lists read for the phones.
    pub phone_lists: u64,
    /// What titles are made of, read for what a phone sees outside its list.
    pub titles: u64,
}

#[derive(Debug, Clone, Copy)]
pub(crate) enum ListRead {
    Build,
    Folders,
    Record,
    PhoneList,
    Titles,
}

static COUNTS: [AtomicU64; 5] = [const { AtomicU64::new(0) }; 5];

pub(crate) fn note(read: ListRead) {
    COUNTS[read as usize].fetch_add(1, Ordering::Relaxed);
}

pub fn list_reads() -> ListReads {
    let count = |read: ListRead| COUNTS[read as usize].load(Ordering::Relaxed);
    ListReads {
        builds: count(ListRead::Build),
        folder_reads: count(ListRead::Folders),
        records: count(ListRead::Record),
        phone_lists: count(ListRead::PhoneList),
        titles: count(ListRead::Titles),
    }
}
