//! Messages sent while Claude is busy, oldest first, handed over when the turn ends as the CLI
//! does with what is typed while it works: texts in a row go as one prompt, a message with images
//! alone (`queue/waitingQueue.ts`).

use cm_chat_proto::limits::{MAX_SEND_CHARS, queue_preview};
use cm_chat_proto::{ChatImage, QueuedMessage};

#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct Entry {
    pub(super) id: String,
    pub(super) key: String,
    pub(super) text: String,
    pub(super) images: Vec<ChatImage>,
    /// Its images could not be attached, or the box would not take it: it stays first, and
    /// nothing after it goes until it is sent again.
    pub(super) is_failed: bool,
}

/// What images take: their ids and previews.
pub(super) fn images_bytes<'a>(images: impl IntoIterator<Item = &'a ChatImage>) -> usize {
    images
        .into_iter()
        .map(|image| image.id.len() + image.thumbnail.as_ref().map_or(0, String::len) + 32)
        .sum()
}

impl Entry {
    pub(super) fn bytes(&self) -> usize {
        self.id.len() + self.key.len() + self.text.len() + images_bytes(&self.images) + 32
    }
}

/// What goes next as one prompt.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct Batch {
    pub(super) entries: Vec<Entry>,
    pub(super) text: String,
    pub(super) images: Vec<ChatImage>,
}

#[derive(Debug, Clone, Default)]
pub(super) struct Queue {
    entries: Vec<Entry>,
}

impl Queue {
    pub(super) fn len(&self) -> usize {
        self.entries.len()
    }

    pub(super) fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }

    pub(super) fn entries(&self) -> &[Entry] {
        &self.entries
    }

    pub(super) fn bytes(&self) -> usize {
        self.entries.iter().map(Entry::bytes).sum()
    }

    pub(super) fn view(&self) -> Vec<QueuedMessage> {
        self.entries
            .iter()
            .map(|entry| QueuedMessage {
                id: entry.id.clone(),
                key: entry.key.clone(),
                text: queue_preview(&entry.text).to_owned(),
                images: entry.images.clone(),
                is_failed: entry.is_failed,
            })
            .collect()
    }

    /// Puts a message at the end; its place, from 1.
    pub(super) fn push(&mut self, entry: Entry) -> u8 {
        self.entries.push(entry);
        u8::try_from(self.entries.len()).unwrap_or(u8::MAX)
    }

    pub(super) fn remove(&mut self, id: &str) -> Option<Entry> {
        let index = self.entries.iter().position(|entry| entry.id == id)?;
        Some(self.entries.remove(index))
    }

    pub(super) fn is_head_failed(&self) -> bool {
        self.entries.first().is_some_and(|entry| entry.is_failed)
    }

    /// The id of the head, while it is failed.
    pub(super) fn failed_head(&self) -> Option<&str> {
        self.entries
            .first()
            .filter(|entry| entry.is_failed)
            .map(|entry| entry.id.as_str())
    }

    /// Sending again tries a failed head again.
    pub(super) fn retry_head(&mut self) {
        if let Some(head) = self.entries.first_mut() {
            head.is_failed = false;
        }
    }

    /// Takes out what goes next: the head and the text-only entries right after it, their texts
    /// joined by a blank line; or an entry with images alone.
    pub(super) fn take_batch(&mut self) -> Option<Batch> {
        let head = self.entries.first()?;
        if !head.images.is_empty() {
            let entry = self.entries.remove(0);
            return Some(Batch {
                text: entry.text.clone(),
                images: entry.images.clone(),
                entries: vec![entry],
            });
        }
        let mut text = head.text.clone();
        let mut count = 1;
        for entry in &self.entries[1..] {
            let joined = format!("{text}\n\n{}", entry.text);
            if !entry.images.is_empty() || joined.chars().count() > MAX_SEND_CHARS {
                break;
            }
            text = joined;
            count += 1;
        }
        let entries: Vec<Entry> = self.entries.drain(..count).collect();
        Some(Batch {
            entries,
            text,
            images: Vec::new(),
        })
    }

    /// A batch that did not go in comes back first, its head failed.
    pub(super) fn put_back(&mut self, mut entries: Vec<Entry>, is_failed: bool) {
        if let Some(head) = entries.first_mut() {
            head.is_failed = is_failed;
        }
        entries.append(&mut self.entries);
        self.entries = entries;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use cm_chat_proto::ImageType;

    fn entry(id: &str, text: &str, images: usize) -> Entry {
        Entry {
            id: id.to_owned(),
            key: format!("k-{id}"),
            text: text.to_owned(),
            images: (0..images)
                .map(|index| ChatImage {
                    id: format!("{id}-{index}"),
                    media_type: ImageType::Png,
                    bytes: 1,
                    thumbnail: None,
                })
                .collect(),
            is_failed: false,
        }
    }

    fn queue(entries: Vec<Entry>) -> Queue {
        Queue { entries }
    }

    #[test]
    fn joins_the_texts_in_a_row_into_one_prompt() {
        let mut waiting = queue(vec![
            entry("a", "one", 0),
            entry("b", "two", 0),
            entry("c", "three", 0),
        ]);
        let batch = waiting.take_batch().expect("a batch");
        assert_eq!(batch.text, "one\n\ntwo\n\nthree");
        assert_eq!(batch.entries.len(), 3);
        assert!(batch.images.is_empty() && waiting.is_empty());
    }

    #[test]
    fn stops_before_an_entry_with_images_and_sends_one_alone() {
        let mut waiting = queue(vec![
            entry("a", "one", 0),
            entry("b", "look", 1),
            entry("c", "three", 0),
        ]);
        let first = waiting.take_batch().expect("a batch");
        assert_eq!((first.text.as_str(), first.entries.len()), ("one", 1));
        let photo = waiting.take_batch().expect("a batch");
        assert_eq!((photo.text.as_str(), photo.images.len()), ("look", 1));
        assert_eq!(waiting.len(), 1);
    }

    #[test]
    fn has_nothing_for_an_empty_list() {
        assert_eq!(Queue::default().take_batch(), None);
    }

    #[test]
    fn keeps_a_joined_prompt_within_what_a_message_may_hold() {
        let long = "x".repeat(MAX_SEND_CHARS - 1);
        let mut waiting = queue(vec![entry("a", &long, 0), entry("b", "more", 0)]);
        assert_eq!(
            waiting.take_batch().map(|batch| batch.entries.len()),
            Some(1)
        );
    }

    #[test]
    fn puts_a_batch_back_first_with_its_head_failed() {
        let mut waiting = queue(vec![entry("a", "one", 0), entry("b", "two", 1)]);
        let batch = waiting.take_batch().expect("a batch");
        waiting.push(entry("c", "three", 0));
        waiting.put_back(batch.entries, true);
        let view = waiting.view();
        assert_eq!(
            view.iter()
                .map(|entry| (entry.id.as_str(), entry.is_failed))
                .collect::<Vec<_>>(),
            [("a", true), ("b", false), ("c", false)]
        );
        assert!(waiting.is_head_failed());
        waiting.retry_head();
        assert!(!waiting.is_head_failed());
    }
}
