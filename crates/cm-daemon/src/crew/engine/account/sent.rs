//! What Claude Manager put into a conversation, until Claude Code took it; and the rows of the
//! conversation the person wrote, told apart by that.

use cm_proto::chat::limits::MAX_IMAGES;
use tokio::time::Instant;

use super::super::{Message, Picture, frame};

/// One thing to put in.
#[derive(Debug, Clone)]
pub(super) struct Held {
    /// The crew's id of the message; none for a prompt, or a word to go on.
    pub(super) id: Option<String>,
    /// As it goes into the box.
    pub(super) text: String,
    /// As it answers a question: without who speaks.
    pub(super) answer: String,
    pictures: Vec<Picture>,
    /// The pictures' ids, once the chat engine holds them.
    pub(super) images: Vec<String>,
    /// How many pictures could not go with it.
    lost: usize,
    pub(super) interrupt: bool,
}

impl Held {
    pub(super) fn words(text: &str) -> Self {
        Self {
            id: None,
            text: frame::inert(text),
            answer: frame::clean(text),
            pictures: Vec::new(),
            images: Vec::new(),
            lost: 0,
            interrupt: false,
        }
    }

    pub(super) fn message(message: Message, interrupt: bool) -> Self {
        Self {
            text: frame::inert(&frame::words(&message)),
            answer: frame::clean(&message.text),
            id: Some(message.id),
            pictures: message.images,
            images: Vec::new(),
            lost: 0,
            interrupt,
        }
    }

    /// Has `hold` keep the pictures, once; those it does not take are lost.
    pub(super) fn hold_pictures(&mut self, mut hold: impl FnMut(&Picture) -> Option<String>) {
        for picture in std::mem::take(&mut self.pictures) {
            match hold(&picture).filter(|_| self.images.len() < MAX_IMAGES) {
                Some(id) => self.images.push(id),
                None => self.lost += 1,
            }
        }
    }

    /// Goes on as words alone.
    pub(super) fn lose_pictures(&mut self) {
        self.lost += std::mem::take(&mut self.images).len();
    }

    /// The words to send, which say what is missing.
    pub(super) fn sent_text(&self) -> String {
        frame::without_pictures(&self.text, self.lost)
    }
}

/// One thing on its way in.
#[derive(Debug, Clone)]
pub(super) struct Sent {
    /// The key of its `send`.
    pub(super) key: String,
    pub(super) held: Held,
    words: String,
    pub(super) at: Instant,
    /// Its pictures did not attach, for the first time then.
    pub(super) failed_at: Option<Instant>,
}

impl Sent {
    pub(super) fn new(key: String, held: Held) -> Self {
        Self {
            key,
            words: words(&held.sent_text()),
            held,
            at: Instant::now(),
            failed_at: None,
        }
    }
}

/// The words alone: what the box, the CLI and the log may add, cut or fold is spacing.
fn words(text: &str) -> String {
    text.split_whitespace()
        .map(|word| {
            word.chars()
                .filter(|character| !character.is_control())
                .collect::<String>()
        })
        .filter(|word| !word.is_empty())
        .collect::<Vec<_>>()
        .join(" ")
}

/// Takes out of `sent` what a row of the conversation says went in; the rest of the row is the
/// person's. `is_cut`: the row holds only the start of its text.
pub(super) fn take(sent: &mut Vec<Sent>, row: &str, is_cut: bool) -> (Vec<Sent>, Option<String>) {
    let row = words(row);
    let mut rest = row.as_str();
    let mut taken = Vec::new();
    while !rest.is_empty() {
        let found = sent.iter().position(|sent| {
            !sent.words.is_empty()
                && (begins(rest, &sent.words) || (is_cut && sent.words.starts_with(rest)))
        });
        let Some(at) = found else {
            break;
        };
        let sent = sent.remove(at);
        rest = rest
            .get(sent.words.len()..)
            .unwrap_or_default()
            .trim_start();
        taken.push(sent);
    }
    let person = (!rest.is_empty()).then(|| rest.to_owned());
    (taken, person)
}

/// Whether `text` begins with `words` as words.
fn begins(text: &str, words: &str) -> bool {
    text.strip_prefix(words)
        .is_some_and(|rest| rest.is_empty() || rest.starts_with(' '))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sent(id: &str, text: &str) -> Sent {
        let mut held = Held::words(text);
        held.id = Some(id.to_owned());
        Sent::new(format!("k-{id}"), held)
    }

    fn ids(taken: &[Sent]) -> Vec<&str> {
        taken
            .iter()
            .filter_map(|sent| sent.held.id.as_deref())
            .collect()
    }

    #[test]
    fn a_row_of_ours_is_taken_and_the_rest_is_the_persons() {
        let mut waiting = vec![sent("a", "Fix\n the login"), sent("b", "And docs")];
        let (taken, person) = take(&mut waiting, " Fix the login ", false);
        assert_eq!((ids(&taken), person), (vec!["a"], None));
        let (taken, person) = take(&mut waiting, "And docs\n\nand this, please", false);
        assert_eq!(ids(&taken), ["b"]);
        assert_eq!(person.as_deref(), Some("and this, please"));
        let (taken, person) = take(&mut waiting, "hello", false);
        assert!(taken.is_empty());
        assert_eq!(person.as_deref(), Some("hello"));
    }

    #[test]
    fn several_in_one_row_and_a_row_cut_short() {
        let mut waiting = vec![sent("a", "one"), sent("b", "two")];
        let (taken, person) = take(&mut waiting, "one\n\ntwo", false);
        assert_eq!((ids(&taken), person), (vec!["a", "b"], None));
        let mut waiting = vec![sent("a", &"long words ".repeat(50))];
        let (taken, person) = take(&mut waiting, "long words long words", true);
        assert_eq!((ids(&taken), person), (vec!["a"], None));
        let mut waiting = vec![sent("a", "fix")];
        assert!(take(&mut waiting, "fixing it myself", false).0.is_empty());
    }
}
