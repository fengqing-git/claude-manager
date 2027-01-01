//! What a conversation takes in memory, about, for the service's bound on all of them; the whole
//! texts of its items are the first thing the service lets go of.

use std::collections::HashSet;

use super::AgyConversation;
use super::streams::Stream;
use crate::conversation::queue::Entry;

impl AgyConversation {
    /// About how many bytes this conversation holds. It grows with what the conversation holds
    /// and shrinks with what it lets go.
    pub fn approx_bytes(&self) -> usize {
        let unnumbered = self
            .unnumbered
            .as_ref()
            .map_or(0, |(_, id, text)| id.len() + text.len());
        let handed: usize = self.handed.iter().map(Entry::bytes).sum();
        std::mem::size_of::<Self>()
            + self.log.bytes()
            + self.items.bytes()
            + self.queue.bytes()
            + self.sent_bytes()
            + handed
            + self.tools.bytes()
            + self.subagents.bytes()
            + self.cards.bytes()
            + self.plans.bytes()
            + self.link.bytes()
            + self.keys.bytes()
            + self.desktop_keys.bytes()
            + unnumbered
            + self.stream.as_ref().map_or(0, Stream::bytes)
            + self.title.len()
            + self.setup.cwd.len()
    }

    /// Lets go of the items' whole texts; the bytes that freed. Text still being said is kept.
    pub fn drop_full_texts(&mut self) -> usize {
        self.items.drop_full()
    }

    /// The ids of the images of every message that waits or is on its way: still needed.
    pub fn images_held(&self) -> HashSet<&str> {
        let sent = self.sent.iter().flat_map(|sent| &sent.entries);
        let entries = sent.chain(&self.handed).chain(self.queue.entries());
        let images = entries.flat_map(|entry: &Entry| &entry.images);
        images.map(|image| image.id.as_str()).collect()
    }
}
