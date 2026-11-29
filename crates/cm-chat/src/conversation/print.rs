//! What memory keeps of a reply's or thinking's whole text once it let the text go
//! ([`super::Conversation::drop_full_texts`], or the bound on whole texts): its length and a hash
//! keyed for this conversation alone, enough to know the text again, word for word, in Claude
//! Code's record. `chat.itemText` then reads it from there (`stage2.md`, 列表與歷史); the
//! plugin's events need carry nothing more.

use std::hash::{BuildHasher, DefaultHasher, Hasher, RandomState};

use cm_chat_proto::limits::cut_bytes;

use super::text::BlockKind;

#[derive(Debug, Clone)]
pub struct TextPrint {
    kind: BlockKind,
    bytes: usize,
    keys: RandomState,
    /// The hash of the text so far, which a block that goes on extends.
    state: DefaultHasher,
}

impl TextPrint {
    /// The print of a block of `kind` whose text is `text`, as memory would keep it.
    pub fn new(kind: BlockKind, text: &str) -> Self {
        Self::of(kind, cut_bytes(text, kind.kept()), &RandomState::new())
    }

    /// `text` is the whole of a block of `kind` as memory kept it.
    pub(super) fn of(kind: BlockKind, text: &str, keys: &RandomState) -> Self {
        let mut print = Self {
            kind,
            bytes: 0,
            keys: keys.clone(),
            state: keys.build_hasher(),
        };
        print.extend(text);
        print
    }

    /// The block went on with `piece`, as far as memory would have kept it.
    pub(super) fn extend(&mut self, piece: &str) {
        let room = self.kind.kept().saturating_sub(self.bytes);
        let piece = cut_bytes(piece, room);
        self.state.write(piece.as_bytes());
        self.bytes += piece.len();
    }

    pub fn kind(&self) -> BlockKind {
        self.kind
    }

    /// How many bytes memory kept of the text.
    pub fn bytes(&self) -> usize {
        self.bytes
    }

    /// What memory kept of `recorded`, a block's text as the record holds it, when that is the
    /// text this print was made of.
    pub fn kept<'a>(&self, recorded: &'a str) -> Option<&'a str> {
        let kept = cut_bytes(recorded, self.kind.kept());
        if kept.len() != self.bytes {
            return None;
        }
        let mut hasher = self.keys.build_hasher();
        hasher.write(kept.as_bytes());
        (hasher.finish() == self.state.finish()).then_some(kept)
    }
}

#[cfg(test)]
mod tests {
    use cm_chat_proto::limits::MAX_THINKING_BYTES;

    use super::*;

    #[test]
    fn knows_the_text_it_was_made_of_and_no_other() {
        let keys = RandomState::new();
        let print = TextPrint::of(BlockKind::Text, "你好, world", &keys);
        assert_eq!(print.kept("你好, world"), Some("你好, world"));
        assert_eq!(print.kept("你好, worle"), None, "same length");
        assert_eq!(print.kept("你好, world!"), None);
        let other = TextPrint::of(BlockKind::Text, "你好, world", &RandomState::new());
        assert_eq!(other.kept("你好, world"), Some("你好, world"));
    }

    #[test]
    fn a_block_that_goes_on_is_known_whole() {
        let keys = RandomState::new();
        let mut print = TextPrint::of(BlockKind::Text, "ab", &keys);
        print.extend("c字");
        assert_eq!(print.bytes(), 6);
        assert_eq!(print.kept("abc字"), Some("abc字"));
        assert_eq!(print.kept("ab"), None);
    }

    #[test]
    fn a_record_longer_than_memory_keeps_is_cut_as_memory_cut_it() {
        let keys = RandomState::new();
        let recorded = format!("{}字字", "a".repeat(MAX_THINKING_BYTES - 1));
        let kept = cut_bytes(&recorded, MAX_THINKING_BYTES);
        assert_eq!(kept.len(), MAX_THINKING_BYTES - 1, "not inside a character");
        let print = TextPrint::of(BlockKind::Thinking, kept, &keys);
        assert_eq!(print.kept(&recorded), Some(kept));
        let mut grown = TextPrint::of(BlockKind::Thinking, &recorded[..10], &keys);
        grown.extend(&recorded[10..]);
        assert_eq!(grown.bytes(), kept.len());
        assert_eq!(grown.kept(&recorded), Some(kept));
    }
}
