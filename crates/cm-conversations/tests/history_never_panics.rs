//! Whatever a transcript holds, and whatever a viewer asks of it, the reader answers without
//! panicking; and records of any shape read the same whole as page by page.
#![allow(clippy::unwrap_used)]

mod common;

use std::collections::HashSet;

use cm_chat::conversation::{BlockKind, TextPrint};
use cm_chat_proto::{ChatItem, ItemBody};
use cm_conversations::history::History;
use common::strategies::{transcript, transcript_with_tasks};
use common::*;
use proptest::prelude::*;

/// Every page from the newest back, oldest first; at most `pages` of them.
fn pages(history: &mut History, limit: u32, pages: usize) -> Option<Vec<ChatItem>> {
    let mut items = Vec::new();
    let mut cursor: Option<String> = None;
    for _ in 0..pages {
        let page = history.page(cursor.as_deref(), Some(limit)).ok()?;
        let mut older = page.items;
        older.extend(items);
        items = older;
        match page.earlier {
            Some(earlier) => cursor = Some(earlier),
            None => return Some(items),
        }
    }
    None
}

fn ask_everything(history: &mut History, items: &[ChatItem]) {
    for item in items {
        let _ = history.item_text(&item.id, 0);
        let _ = history.item_text(&item.id, 3);
        if let ItemBody::User { images, .. } = &item.body {
            for image in images {
                let _ = history.image(&image.id, 0);
            }
        }
        let kind = match &item.body {
            ItemBody::Assistant { .. } => Some(BlockKind::Text),
            ItemBody::Thinking { .. } => Some(BlockKind::Thinking),
            _ => None,
        };
        if let (Some(kind), Some(text)) = (kind, texts(std::slice::from_ref(item)).pop()) {
            let print = TextPrint::new(kind, &text);
            let _ = history.let_go_text(&item.id, &print, Some(&item.id));
            let _ = history.let_go_text(&item.id, &print, None);
        }
    }
    let _ = history.title();
    let _ = history.cli_title();
}

proptest! {
    #![proptest_config(ProptestConfig { cases: 48, ..ProptestConfig::default() })]

    #[test]
    fn arbitrary_bytes_never_panic_the_reader(bytes in prop::collection::vec(any::<u8>(), 0..2048)) {
        let scratch = scratch();
        write(scratch.path(), &[], &bytes);
        if let Ok(mut history) = History::open(storage(scratch.path())) {
            let items = pages(&mut history, 3, 1000).unwrap_or_default();
            ask_everything(&mut history, &items);
        }
    }

    #[test]
    fn records_of_any_shape_read_the_same_whole_and_page_by_page(
        records in prop_oneof![transcript(), transcript_with_tasks()],
        limit in 1_u32..6,
    ) {
        let scratch = scratch();
        write(scratch.path(), &records, b"");
        let whole = read(scratch.path());
        prop_assert_eq!(&whole.earlier, &None);
        let mut history = open(scratch.path());
        let paged = pages(&mut history, limit, 1000).unwrap();
        prop_assert_eq!(&paged, &whole.items);
        let ids: HashSet<&str> = paged.iter().map(|item| item.id.as_str()).collect();
        prop_assert_eq!(ids.len(), paged.len());
        prop_assert!(paged.windows(2).all(|pair| pair[0].order < pair[1].order));
        ask_everything(&mut history, &paged);
    }

    #[test]
    fn whatever_a_viewer_asks_is_answered(text in "\\PC{0,60}", offset in any::<u32>()) {
        let mut history = open(&fixture("conversation"));
        let _ = history.page(Some(&text), None);
        let _ = history.item_text(&text, offset);
        let _ = history.image(&text, offset);
        let _ = history.let_go_text(&text, &TextPrint::new(BlockKind::Text, &text), Some(&text));
        let page = history.page(None, None).unwrap();
        for item in &page.items {
            let _ = history.item_text(&item.id, offset);
        }
    }
}
