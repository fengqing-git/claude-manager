//! What went into a goal's conversation, to know whose words a row of it is: the daemon's own, the
//! person's that the daemon put in for them, or the person's own typing. One row may hold several,
//! and only what is left of it is the person's.

use std::collections::VecDeque;

use cm_proto::chat::QueuedMessage;
use jiff::Timestamp;

use super::super::pending::What;
use super::super::prompt;
use super::super::sending::{LEAD_KEY, NEWS_KEY, Sending, Sent};

/// Messages of a kind remembered at once.
const MAX_REMEMBERED: usize = 64;
/// Shorter words are only known where a row begins with them.
const SHORT_CHARS: usize = 24;
/// As much of the daemon's own words as tells them from any other, where the rest was changed.
const BEGINNING_CHARS: usize = 300;

/// A row of the conversation.
pub(super) struct Row<'a> {
    pub(super) text: &'a str,
    /// It is only the row's start.
    pub(super) is_cut: bool,
    /// The pictures known to have come with it.
    pub(super) images: usize,
}

impl Row<'_> {
    /// How many pictures came with it: of those typed in the terminal only its marks tell,
    /// `[Image #1]`.
    pub(super) fn pictures(&self) -> usize {
        let marks = self.text.split("[Image #").skip(1).filter(|rest| {
            rest.split_once(']').is_some_and(|(number, _)| {
                !number.is_empty() && number.bytes().all(|byte| byte.is_ascii_digit())
            })
        });
        self.images.max(marks.count())
    }
}

/// The person's words in a row.
#[derive(Debug, PartialEq, Eq)]
pub(super) struct Persons {
    pub(super) words: String,
    /// When they were sent, the latest of them.
    pub(super) at: Timestamp,
}

#[derive(Default)]
pub(super) struct Entered {
    /// The daemon's own: a row may come again, after a stop.
    ours: VecDeque<String>,
    said: VecDeque<(String, Timestamp)>,
    /// What the person sent into the conversation themselves, by its key, as it was queued.
    direct: VecDeque<(String, String, Timestamp)>,
}

/// The words alone: what the box, the CLI and the log may add, cut or fold is spacing.
fn flat(text: &str) -> String {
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

fn push<T>(kept: &mut VecDeque<T>, new: T) {
    kept.push_back(new);
    while kept.len() > MAX_REMEMBERED {
        kept.pop_front();
    }
}

/// Where `words` are in `row`, as words; short ones only at its start.
fn find(row: &str, words: &str, is_cut: bool) -> Option<usize> {
    if words.is_empty() {
        return None;
    }
    let ends = |at: usize| {
        let rest = &row[at + words.len()..];
        rest.is_empty() || rest.starts_with(' ')
    };
    if row.starts_with(words) && ends(0) || is_cut && words.starts_with(row) {
        return Some(0);
    }
    if words.chars().count() < SHORT_CHARS {
        return None;
    }
    row.match_indices(words)
        .map(|(at, _)| at)
        .find(|at| row[..*at].ends_with(' ') && ends(*at))
}

/// What a part of a row is.
enum Part {
    /// As much of the row, and when the person sent it; none for the daemon's own.
    Known(usize, Option<Timestamp>),
    /// The daemon's own, not as it went in: how much of the row it takes is not known.
    Changed,
}

impl Entered {
    pub(super) fn note(&mut self, sent: &Sent) {
        let words = flat(&sent.text);
        match &sent.what {
            Sending::News(_) | Sending::Kept(What::Line) => push(&mut self.ours, words),
            // A goal another lead opened begins with that lead's brief, not the person's words.
            Sending::Kept(What::First) if prompt::is_opened(&sent.text) => {
                push(&mut self.ours, words);
            }
            Sending::Kept(What::First | What::Said(_)) => push(&mut self.said, (words, sent.at)),
        }
    }

    /// The conversation's queue: what the person sent it themselves is there as they did.
    pub(super) fn queued(&mut self, queue: &[QueuedMessage], now: Timestamp) {
        for entry in queue {
            let is_daemons = entry.key.starts_with(LEAD_KEY) || entry.key.starts_with(NEWS_KEY);
            if is_daemons || self.direct.iter().any(|(key, ..)| *key == entry.key) {
                continue;
            }
            push(
                &mut self.direct,
                (entry.key.clone(), flat(&entry.text), now),
            );
        }
    }

    /// The person's words in `row`, which is read now; `None` where it is the daemon's alone.
    pub(super) fn persons_in(&mut self, row: &Row<'_>, now: Timestamp) -> Option<Persons> {
        let whole = flat(row.text);
        if whole.is_empty() {
            // Pictures alone.
            let at = self.said.iter().position(|(words, _)| words.is_empty());
            let sent = at.and_then(|at| self.said.remove(at)).map(|(_, at)| at);
            return (row.images > 0).then(|| Persons {
                words: String::new(),
                at: sent.unwrap_or(now),
            });
        }
        let mut rest = whole.as_str();
        let mut words: Vec<&str> = Vec::new();
        let mut sent: Option<Timestamp> = None;
        while !rest.is_empty() {
            let (at, part) = self
                .next_in(rest, row.is_cut)
                .unwrap_or((rest.len(), Part::Known(0, None)));
            if at > 0 {
                // Typed in the terminal, or not known again.
                words.push(rest[..at].trim_end());
                sent = sent.max(Some(now));
            }
            match part {
                Part::Changed => break,
                Part::Known(length, by) => {
                    if let Some(by) = by {
                        words.push(&rest[at..at + length]);
                        sent = sent.max(Some(by));
                    }
                    rest = rest[at + length..].trim_start();
                }
            }
        }
        let at = sent?;
        let is_whole = words.join(" ") == whole;
        Some(Persons {
            words: if is_whole {
                row.text.to_owned()
            } else {
                words.join(" ")
            },
            at,
        })
    }

    /// The first thing that went in which `rest` holds, and where; what the person said is
    /// known once.
    fn next_in(&mut self, rest: &str, is_cut: bool) -> Option<(usize, Part)> {
        let length = |words: &str, at: usize| words.len().min(rest.len() - at);
        let mut found: Option<(usize, Part)> = None;
        let is_first = |at: usize, found: &Option<(usize, Part)>| {
            found.as_ref().is_none_or(|(before, _)| at < *before)
        };
        for words in &self.ours {
            if let Some(at) = find(rest, words, is_cut)
                && is_first(at, &found)
            {
                found = Some((at, Part::Known(length(words, at), None)));
            }
        }
        if found.is_none() {
            let begins = |words: &String| -> Option<usize> {
                let beginning: String = words.chars().take(BEGINNING_CHARS).collect();
                (beginning.len() >= SHORT_CHARS).then(|| rest.find(&beginning))?
            };
            let changed = self.ours.iter().filter_map(begins).min();
            let is_line = prompt::is_handover(rest).then_some(0);
            if let Some(at) = changed.into_iter().chain(is_line).min() {
                found = Some((at, Part::Changed));
            }
        }
        let mut taken = None;
        for (index, (words, sent)) in self.said.iter().enumerate() {
            if let Some(at) = find(rest, words, is_cut)
                && is_first(at, &found)
            {
                found = Some((at, Part::Known(length(words, at), Some(*sent))));
                taken = Some((true, index));
            }
        }
        for (index, (_, words, sent)) in self.direct.iter().enumerate() {
            if let Some(at) = find(rest, words, is_cut)
                && is_first(at, &found)
            {
                found = Some((at, Part::Known(length(words, at), Some(*sent))));
                taken = Some((false, index));
            }
        }
        match taken {
            Some((true, index)) => drop(self.said.remove(index)),
            // Its key stays known: the queue may show it a moment longer.
            Some((false, index)) => self.direct[index].1.clear(),
            None => {}
        }
        found
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const NEWS: &str = "[Crew update] The login page is done: 4 files changed.\nRead it.";
    const LINE: &str = "[Pilot handed over from A to B: A was paused] Continue where you left off.";

    fn at(second: i64) -> Timestamp {
        Timestamp::from_second(second).unwrap()
    }

    fn now() -> Timestamp {
        at(1000)
    }

    fn sent(what: Sending, text: &str, second: i64) -> Sent {
        Sent {
            at: at(second),
            ..Sent::new("lead-k".into(), text.into(), what)
        }
    }

    fn entered() -> Entered {
        let mut entered = Entered::default();
        entered.note(&sent(Sending::News(vec![1]), NEWS, 1));
        entered.note(&sent(Sending::Kept(What::Line), LINE, 2));
        let said = Sending::Kept(What::Said("k1".into()));
        entered.note(&sent(said, "And docs", 30));
        entered
    }

    fn row(text: &str) -> Row<'_> {
        Row {
            text,
            is_cut: false,
            images: 0,
        }
    }

    fn persons(entered: &mut Entered, text: &str) -> Option<(String, Timestamp)> {
        let persons = entered.persons_in(&row(text), now())?;
        Some((persons.words, persons.at))
    }

    #[test]
    fn the_daemons_own_words_are_not_the_persons_however_often_they_come() {
        let mut entered = entered();
        for text in [NEWS, LINE, NEWS, &format!("{LINE}\n\n{NEWS}")] {
            assert_eq!(persons(&mut entered, text), None, "{text}");
        }
        let cut = Row {
            is_cut: true,
            ..row(&NEWS[..40])
        };
        assert_eq!(entered.persons_in(&cut, now()), None);
        let changed = format!("{NEWS} [folded]");
        assert!(persons(&mut entered, &changed).is_some(), "what follows it");
        let mut long = Entered::default();
        long.note(&sent(Sending::News(vec![1]), &"word ".repeat(200), 1));
        let altered = format!("{} … folded", "word ".repeat(150));
        assert_eq!(persons(&mut long, &altered), None);
    }

    #[test]
    fn a_line_of_a_change_of_pilots_is_the_daemons_even_from_before_the_role_was_renamed() {
        for line in [
            "[Pilot handed over from C to D: C was paused] Continue where you left off.",
            "[Lead handed over from C to D: C was paused] Continue where you left off.",
        ] {
            assert_eq!(persons(&mut Entered::default(), line), None, "{line}");
        }
        let typed = "Lead the way";
        assert!(persons(&mut Entered::default(), typed).is_some());
    }

    #[test]
    fn what_the_person_said_counts_as_when_they_sent_it() {
        let mut entered = entered();
        assert_eq!(
            persons(&mut entered, "And\n docs"),
            Some(("And\n docs".into(), at(30)))
        );
        assert_eq!(
            persons(&mut entered, "And docs"),
            Some(("And docs".into(), now())),
            "typed again"
        );
    }

    #[test]
    fn only_what_is_left_of_a_row_is_the_persons() {
        let mut entered = entered();
        assert_eq!(
            persons(&mut entered, &format!("{NEWS}\n\nAnd docs")),
            Some(("And docs".into(), at(30)))
        );
        assert_eq!(
            persons(&mut entered, &format!("Yes, land it.\n\n{NEWS}")),
            Some(("Yes, land it.".into(), now()))
        );
    }

    #[test]
    fn what_waited_in_the_queue_was_sent_then() {
        let mut entered = entered();
        let entry = |key: &str, text: &str| QueuedMessage {
            id: key.into(),
            key: key.into(),
            text: text.into(),
            images: Vec::new(),
            is_failed: false,
            stage: None,
        };
        let queue = [entry("k9", "Land it"), entry("news-1", "x")];
        entered.queued(&queue, at(50));
        entered.queued(&queue, at(60));
        assert_eq!(
            persons(&mut entered, "Land it"),
            Some(("Land it".into(), at(50)))
        );
    }

    #[test]
    fn a_goal_another_lead_opened_begins_with_none_of_the_persons_words() {
        let opened = prompt::opened("Login", "oabc12", "Make signup.");
        let mut entered = Entered::default();
        entered.note(&sent(Sending::Kept(What::First), &opened, 5));
        assert_eq!(persons(&mut entered, &opened), None);
        assert_eq!(
            persons(&mut entered, &format!("{opened}\n\nAnd docs")),
            Some(("And docs".into(), now())),
            "typed after it"
        );
        let mut asked = Entered::default();
        asked.note(&sent(Sending::Kept(What::First), "Make signup.", 5));
        assert_eq!(
            persons(&mut asked, "Make signup."),
            Some(("Make signup.".into(), at(5)))
        );
    }

    #[test]
    fn pictures_alone_are_the_persons_too() {
        let mut entered = entered();
        let said = Sending::Kept(What::Said("k2".into()));
        entered.note(&sent(said, "", 40));
        let pictures = Row {
            images: 1,
            ..row("")
        };
        assert_eq!(entered.persons_in(&pictures, now()).unwrap().at, at(40));
        assert_eq!(entered.persons_in(&pictures, now()).unwrap().at, now());
        assert_eq!(entered.persons_in(&row(""), now()), None);
    }

    #[test]
    fn a_row_tells_how_many_pictures_came_with_it() {
        for (text, images, pictures) in [
            ("Like this", 2, 2),
            ("", 1, 1),
            ("[Image #1] Like [Image #12] this", 0, 2),
            ("[Image #x] [Image #] [Image #3", 0, 0),
        ] {
            let row = Row {
                images,
                ..row(text)
            };
            assert_eq!(row.pictures(), pictures, "{text}");
        }
    }
}
