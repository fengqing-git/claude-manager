//! Which message of a conversation's past is which of those this app kept: `agy` gives a message
//! no name there, and has no word of one that was made of pictures alone, but for the one it puts
//! before each in its mode for plans.

use std::collections::{BTreeMap, HashMap, HashSet};

use crate::agy::kept::{AgySaid, print_of};
use crate::agy::plan::behind_plan;
use crate::agy::wire::step_number;

/// Above this many comparisons only the plain way through is tried.
const MAX_CELLS: usize = 4_000_000;

/// How likely it is that `agy` has it. Two of any kind are worth more than one of the best.
const ANSWERED: u32 = 24;
/// It never answered it, or may never have had it.
const DOUBTFUL: u32 = 20;
/// Its program was gone before anybody heard a word.
const UNANSWERED: u32 = 16;
/// Beside that: it stands behind what stood before it as it was sent.
const IN_PLACE: u32 = 1;

/// A message as `agy` tells it.
#[derive(Debug, Clone, Copy)]
pub(super) struct Asked<'a> {
    pub(super) words: &'a str,
    /// The step or the call told last before it.
    pub(super) after: Option<&'a str>,
}

/// How many messages are told before each step and call.
#[derive(Debug, Default)]
pub(super) struct Before<'a> {
    names: HashMap<&'a str, usize>,
    steps: BTreeMap<u64, usize>,
}

impl<'a> Before<'a> {
    pub(super) fn note(&mut self, name: &'a str, count: usize) {
        self.names.entry(name).or_insert(count);
        if let Some(step) = step_number(name) {
            self.steps.entry(step).or_insert(count);
        }
    }

    /// A step that was stopped is told no more: then of the last one before it.
    fn of(&self, name: &str) -> Option<usize> {
        let known = self.names.get(name).copied();
        known.or_else(|| {
            let (_, count) = self.steps.range(..=step_number(name)?).next_back()?;
            Some(*count)
        })
    }
}

/// For each of the messages `told`, which of `kept` it is, both in the order they were sent in. In
/// its mode for plans `agy` tells a message with a word before it that nobody sent.
/// `unanswered` are the keys of what the program before was given last, and `before` says how many
/// messages are told before what of the steps and calls.
pub(super) fn matched(
    told: &[Asked<'_>],
    kept: &[&AgySaid],
    unanswered: &HashSet<String>,
    before: &Before<'_>,
) -> Vec<Option<usize>> {
    let prints: Vec<(String, Option<String>)> = told
        .iter()
        .map(|one| (print_of(one.words), behind_plan(one.words).map(print_of)))
        .collect();
    let is_same = |at: usize, of: usize| {
        let (whole, rest) = &prints[at];
        let print = &kept[of].print;
        // Whatever stands before what was told as it was sent is another one.
        let since = kept[of].after.as_deref().and_then(|name| before.of(name));
        since.is_none_or(|since| since <= at)
            && !kept[of].is_untold
            && (print == whole || rest.as_ref() == Some(print))
    };
    // Before the first of them nothing was told at all.
    let is_in_place = |at: usize, of: usize| {
        let after = told[at].after.unwrap_or_default();
        Some(kept[of].after.as_deref()? == after)
    };
    let worth_of: Vec<u32> = kept
        .iter()
        .map(|said| {
            if said.keys.iter().any(|key| unanswered.contains(key)) {
                UNANSWERED
            } else if said.is_unheard || said.words.is_some() {
                DOUBTFUL
            } else {
                ANSWERED
            }
        })
        .collect();
    let is_plain = |at: usize, of: usize| {
        is_same(at, of) && worth_of[of] == ANSWERED && is_in_place(at, of) != Some(false)
    };
    let mut found = vec![None; told.len()];
    let shorter = told.len().min(kept.len());
    let first = (0..shorter)
        .find(|at| !is_plain(*at, *at))
        .unwrap_or(shorter);
    let last = (0..shorter - first)
        .find(|back| {
            let (at, of) = (told.len() - 1 - back, kept.len() - 1 - back);
            // The one told before it may be the one: then their order is what is left.
            !is_plain(at, of) || (at > first && is_plain(at - 1, of))
        })
        .unwrap_or(shorter - first);
    for (at, one) in found.iter_mut().enumerate().take(first) {
        *one = Some(at);
    }
    for back in 0..last {
        found[told.len() - 1 - back] = Some(kept.len() - 1 - back);
    }
    let (rows, columns) = (told.len() - first - last, kept.len() - first - last);
    if rows.saturating_mul(columns) > MAX_CELLS {
        let mut next = first;
        for (at, one) in found.iter_mut().enumerate().skip(first).take(rows) {
            if let Some(of) = (next..first + columns).find(|of| is_same(at, *of)) {
                *one = Some(of);
                next = of + 1;
            }
        }
        return found;
    }
    // The most of them in the same order. `best[row][column]` is of what stands behind both.
    let width = columns + 1;
    let mut best = vec![0_u32; (rows + 1) * width];
    let worth = |row: usize, column: usize| {
        let (at, of) = (first + row, first + column);
        let place = u32::from(is_in_place(at, of) == Some(true)) * IN_PLACE;
        is_same(at, of).then(|| worth_of[of] + place)
    };
    for row in (0..rows).rev() {
        for column in (0..columns).rev() {
            let passed = best[(row + 1) * width + column].max(best[row * width + column + 1]);
            let taken =
                worth(row, column).map(|worth| worth + best[(row + 1) * width + column + 1]);
            best[row * width + column] = passed.max(taken.unwrap_or(0));
        }
    }
    let (mut row, mut column) = (0, 0);
    while row < rows && column < columns {
        let here = best[row * width + column];
        let taken = worth(row, column).map(|worth| worth + best[(row + 1) * width + column + 1]);
        if taken == Some(here) {
            found[first + row] = Some(first + column);
            row += 1;
            column += 1;
        } else if best[row * width + column + 1] == here {
            // Of two that are the same it is the one that was said first.
            column += 1;
        } else {
            row += 1;
        }
    }
    found
}

#[cfg(test)]
mod tests {
    use cm_chat_proto::Timestamp;
    use pretty_assertions::assert_eq;

    use super::*;

    /// A word behind `!` was never answered, and one behind `?` went to a program that was gone.
    /// What stands behind `@` was told before it.
    fn found(told: &'static str, kept: &'static str) -> Vec<Option<usize>> {
        let placed = |word: &'static str| match word.split_once('@') {
            Some((words, after)) => (words, Some(after)),
            None => (word, None),
        };
        let told: Vec<Asked<'_>> = told
            .split_whitespace()
            .map(|word| {
                let (words, after) = placed(word);
                Asked { words, after }
            })
            .collect();
        let keep = |(index, word): (usize, &'static str)| {
            let (word, after) = placed(word);
            let words = word.trim_start_matches(['!', '?']);
            let id = format!("said-{index}");
            let mut said = AgySaid::new(&id, words, Timestamp::UNIX_EPOCH, Vec::new());
            said.is_unheard = word.starts_with('!');
            said.keys = vec![word.to_owned()];
            said.after = after.map(str::to_owned);
            said
        };
        let kept: Vec<AgySaid> = kept.split_whitespace().enumerate().map(keep).collect();
        let kept: Vec<&AgySaid> = kept.iter().collect();
        let keys = kept.iter().flat_map(|said| said.keys.clone());
        let unanswered = keys.filter(|key| key.starts_with('?')).collect();
        let mut before = Before::default();
        for (at, one) in told.iter().enumerate() {
            if let Some(name) = one.after {
                before.note(name, at);
            }
        }
        matched(&told, &kept, &unanswered, &before)
    }

    #[test]
    fn the_same_words_are_told_apart_by_their_order() {
        assert_eq!(found("", ""), []);
        assert_eq!(found("a b a", "a b a"), [Some(0), Some(1), Some(2)]);
        // Two were said elsewhere, in a terminal.
        assert_eq!(
            found("a x b x a", "a b a"),
            [Some(0), None, Some(1), None, Some(2)]
        );
        // One was never written down.
        assert_eq!(found("a a", "a b a"), [Some(0), Some(2)]);
        assert_eq!(found("x a b c", "a b c"), [None, Some(0), Some(1), Some(2)]);
        // A fork has only the first of them.
        assert_eq!(found("a b", "a b c a b"), [Some(0), Some(1)]);
        assert_eq!(found("a b c", ""), [None, None, None]);
    }

    /// They were said here and elsewhere.
    #[test]
    fn the_same_words_are_told_apart_by_what_stands_before_them() {
        assert_eq!(found("a@1 a@2", "a@2"), [None, Some(0)]);
        // Nothing came of the first of them, and the program before had been given another one.
        assert_eq!(found("a@1 a@1 b", "x@1 a@1"), [Some(1), None, None]);
        assert_eq!(found("a@1 a@2", "a@1"), [Some(0), None]);
        // Said once more there right behind it: the first is the one that was said first.
        assert_eq!(found("b a@1 a@1", "x a@1"), [None, Some(1), None]);
        // Before the first of them nothing was told at all.
        assert_eq!(found("a a@1", "a@1"), [None, Some(0)]);
        assert_eq!(
            found("a a@1 a@2 a@3", "a a@1 a@3"),
            [Some(0), Some(1), None, Some(2)]
        );
        // Where nothing fits, their order is what is left.
        assert_eq!(found("a@1 b@2", "a@7 b@8"), [Some(0), Some(1)]);
        assert_eq!(found("a@1 a@2", "a@7 a@1"), [Some(0), Some(1)]);
    }

    /// The program was gone with it, and the same was said elsewhere before.
    #[test]
    fn one_told_before_what_was_known_as_it_was_sent_is_another() {
        assert_eq!(found("a@1 b@2", "?a@2"), [None, None]);
        assert_eq!(found("a@1 b@2 a@2", "?a@2"), [None, None, Some(0)]);
        assert_eq!(found("a@1 b@2 a@3", "?a@2"), [None, None, Some(0)]);
        // The step it stood behind was stopped, and is told no more.
        let told = "a@step-1 b@step-3 a@step-5";
        assert_eq!(found(told, "a@step-7"), [None, None, Some(0)]);
        assert_eq!(found(told, "a@step-4"), [None, None, Some(0)]);
    }

    #[test]
    fn one_that_went_twice_is_known_by_the_time_it_was_answered() {
        assert_eq!(
            found("a b b c", "a !b b c"),
            [Some(0), Some(1), Some(2), Some(3)]
        );
        assert_eq!(found("a b c", "a !b b c"), [Some(0), Some(2), Some(3)]);
        assert_eq!(found("b", "!b b"), [Some(1)]);
    }

    /// In the mode for plans there is a word of them, and in the others there is none.
    #[test]
    fn pictures_are_known_by_what_stood_before_them() {
        let kept: Vec<AgySaid> = ["step-1", "step-3", "step-5"]
            .into_iter()
            .map(|after| {
                let mut said = AgySaid::new(after, "", Timestamp::UNIX_EPOCH, Vec::new());
                said.after = Some(after.to_owned());
                said
            })
            .collect();
        let kept: Vec<&AgySaid> = kept.iter().collect();
        let found = |behind: &[&str]| {
            let tell = |after| Asked {
                words: "/plan",
                after: Some(after),
            };
            let told: Vec<Asked<'_>> = behind.iter().copied().map(tell).collect();
            matched(&told, &kept, &HashSet::new(), &Before::default())
        };
        assert_eq!(found(&["step-3"]), [Some(1)]);
        assert_eq!(found(&["step-3", "step-5"]), [Some(1), Some(2)]);
        assert_eq!(found(&["step-1", "step-5"]), [Some(0), Some(2)]);
        assert_eq!(found(&["call-9"]), [Some(0)], "one of them it is");
    }

    /// The first of two was sent in another mode, and `agy` has no word of it.
    #[test]
    fn pictures_that_are_never_told_are_none_of_those_that_are() {
        let mut kept = [false, true, false].map(|is_untold| {
            let mut said = AgySaid::new("said", "", Timestamp::UNIX_EPOCH, Vec::new());
            said.is_untold = is_untold;
            said.after = Some("step-1".to_owned());
            said
        });
        let told = [Asked {
            words: "/plan",
            after: Some("step-1"),
        }];
        let find = |kept: &[AgySaid]| {
            let kept: Vec<&AgySaid> = kept.iter().collect();
            matched(&told, &kept, &HashSet::new(), &Before::default())
        };
        assert_eq!(find(&kept[1..]), [Some(1)]);
        kept[0].is_untold = true;
        assert_eq!(find(&kept[..2]), [None]);
    }

    #[test]
    fn one_whose_program_was_gone_is_the_last_to_be_known_again() {
        assert_eq!(found("a", "a ?a"), [Some(0)]);
        assert_eq!(found("a a", "!a a ?a"), [Some(0), Some(1)]);
        assert_eq!(found("a a a", "!a a ?a"), [Some(0), Some(1), Some(2)]);
        assert_eq!(found("a b", "a ?b"), [Some(0), Some(1)]);
    }
}
