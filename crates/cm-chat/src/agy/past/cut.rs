//! What the model was saying as its turn was cut short. `agy` keeps such a step and tells nothing
//! of it, so what was shown of it ([`AgyCut`]) is put back among what is told, where it stood.

use std::collections::HashMap;

use super::reader::Told;
use crate::agy::failure::is_marked;
use crate::agy::kept::{AgyCut, AgySaid, print_of};
use crate::agy::wire::step_number;
use crate::conversation::BlockKind;

/// `found` has which of `asked` each message is that is told, and `woken` what the model began by
/// itself, by the name of what it began with. `known` are all of these, oldest first. `is_cut`: the
/// conversation is another one's up to a message that is left out.
pub(super) fn put_back(
    told: &mut Vec<Told>,
    found: &[Option<usize>],
    asked: &[&AgySaid],
    woken: &HashMap<&str, &AgySaid>,
    known: &[AgySaid],
    is_cut: bool,
) {
    let message_of = |said: &AgySaid| {
        let of = asked.iter().position(|one| std::ptr::eq(*one, said))?;
        found.iter().position(|found| *found == Some(of))
    };
    // One may stand behind what the one before it brings back.
    for (at, said) in known.iter().enumerate() {
        let Some(cut) = &said.cut else { continue };
        let is_of_step = |one: &Told, of: BlockKind| match one {
            Told::Said { kind, step, .. } => *kind == of && step.as_ref() == Some(&cut.step),
            Told::Asked(_) | Told::Call(_) => false,
        };
        if told.iter().any(|one| is_of_step(one, BlockKind::Text)) {
            continue;
        }
        let message = message_of(said);
        let from = match message {
            Some(message) => behind_message(told, message),
            None => {
                let mut before = known[..at].iter().rev();
                beginning(told, said, before.find_map(message_of))
            }
        };
        let Some(from) = from else { continue };
        let joined = |message: usize| {
            let said = found.get(message).copied().flatten().map(|of| asked[of]);
            said.is_some_and(|said| said.is_joined)
        };
        let is_begun = |name: &str| woken.contains_key(name) && said.woken.as_deref() != Some(name);
        let place = place_of(told, cut, from, joined, is_begun);
        if is_cut && message.is_none() && place == told.len() {
            // It may be what is left out.
            continue;
        }
        let goes_on = told.get(place).is_some_and(|one| match one {
            // An error is the end of it all.
            Told::Said { text, .. } => is_later(one, cut) && !is_marked(text),
            Told::Asked(_) | Told::Call(_) => false,
        });
        let next = known[at + 1..].iter().find(|one| !one.is_joined);
        let is_next_told = next.is_none_or(|next| next.print != print_of(""));
        if said.turn.is_none() && goes_on && is_next_told {
            // Nobody was there to hear its end, and the model said it once more in another step.
            continue;
        }
        let thought = told
            .iter()
            .position(|one| is_of_step(one, BlockKind::Thinking));
        let part = |kind, words: &String| Told::Said {
            kind,
            step: Some(cut.step.clone()),
            text: words.clone(),
        };
        let mut parts = Vec::new();
        if thought.is_none() && !cut.thought.is_empty() {
            parts.push(part(BlockKind::Thinking, &cut.thought));
        }
        if !cut.text.is_empty() {
            parts.push(part(BlockKind::Text, &cut.text));
        }
        let place = thought.map_or(place, |thought| thought + 1);
        told.splice(place..place, parts);
    }
}

fn behind(told: &[Told], name: &str) -> Option<usize> {
    let at = told.iter().rposition(|one| one.name() == Some(name))?;
    Some(at + 1)
}

fn behind_message(told: &[Told], message: usize) -> Option<usize> {
    let asked = told.iter().enumerate().filter(|(_, one)| is_asked(one));
    asked.map(|(at, _)| at + 1).nth(message)
}

/// Where what came of `said` begins, which is no message that is told; `before` is the last one
/// before it that is. `None` where nothing says that the conversation still has it.
fn beginning(told: &[Told], said: &AgySaid, before: Option<usize>) -> Option<usize> {
    if let Some(name) = &said.woken {
        let at = told.iter().position(|one| one.name() == Some(name));
        if at.is_some() {
            return at;
        }
    } else if said.print != print_of("") {
        // Pictures alone are told as nothing, and any other is told.
        return None;
    }
    let from = match &said.after {
        Some(name) => behind(told, name)?,
        None if said.woken.is_some() => return None,
        None => 0,
    };
    let before = before.and_then(|before| behind_message(told, before));
    Some(from.max(before.unwrap_or(0)))
}

/// Where in the turn that goes on at `from` the step stood. `is_joined` tells of a message whether it
/// went into a turn that ran, and `is_begun` of a name whether the model began by itself with that.
fn place_of(
    told: &[Told],
    cut: &AgyCut,
    from: usize,
    is_joined: impl Fn(usize) -> bool,
    is_begun: impl Fn(&str) -> bool,
) -> usize {
    // Where that name is told no more, only what came later says where it was.
    let known = match &cut.after {
        Some(name) => behind(told, name).map(|at| at.max(from)),
        None => Some(from),
    };
    let mut message = told[..known.unwrap_or(from)]
        .iter()
        .filter(|one| is_asked(one))
        .count();
    for (at, one) in told.iter().enumerate().skip(known.unwrap_or(from)) {
        let is_over = match one {
            Told::Asked(_) => {
                message += 1;
                !is_joined(message - 1)
            }
            Told::Said { .. } | Told::Call(_) => is_later(one, cut),
        };
        // What went into the turn went there while a tool ran, before the model said more.
        let is_there = known.is_some() && !is_asked(one);
        if is_over || is_there || one.name().is_some_and(&is_begun) {
            return at;
        }
    }
    told.len()
}

/// Whether it is a step behind the one that was cut short.
fn is_later(one: &Told, cut: &AgyCut) -> bool {
    match one {
        Told::Said { step, .. } => step.as_deref().and_then(step_number) > step_number(&cut.step),
        Told::Asked(_) | Told::Call(_) => false,
    }
}

fn is_asked(one: &Told) -> bool {
    matches!(one, Told::Asked(_))
}

#[cfg(test)]
mod tests {
    use cm_chat_proto::{Timestamp, TurnEndReason};
    use pretty_assertions::assert_eq;

    use super::*;
    use crate::agy::kept::AgyTurnKept;

    /// `>` before a message, `~` before a thought, `!` before an error, and the step behind `@`.
    fn told(words: &str) -> Vec<Told> {
        let one = |word: &str| {
            let (word, step) = word.split_once('@').unwrap_or((word, "0"));
            let said = |kind, text: &str| Told::Said {
                kind,
                step: Some(format!("step-{step}")),
                text: text.to_owned(),
            };
            match word.split_at(1) {
                (">", words) => Told::Asked(words.to_owned()),
                ("~", words) => said(BlockKind::Thinking, words),
                ("!", words) => said(BlockKind::Text, &format!("⚠ agent executor error: {words}")),
                _ => said(BlockKind::Text, word),
            }
        };
        words.split_whitespace().map(one).collect()
    }

    fn shown(told: &[Told]) -> String {
        let one = |one: &Told| match one {
            Told::Asked(words) => format!(">{words}"),
            Told::Said { kind, text, .. } if *kind == BlockKind::Thinking => format!("~{text}"),
            Told::Said { text, .. } => text.replace("⚠ agent executor error: ", "!"),
            Told::Call(call) => call.id.clone(),
        };
        told.iter().map(one).collect::<Vec<_>>().join(" ")
    }

    /// Of what is kept, `b` was stopped in step 3, before which step 1 was told last. A message in
    /// brackets joined a turn, and `+` is pictures alone, sent behind step 3. Of `b?` nobody heard
    /// how its turn ended.
    fn after(told_as: &str, kept: &str, is_cut: bool) -> String {
        let keep = |word: &str| {
            let words = word.trim_matches(['(', ')', '?']);
            let print = if words == "+" { "" } else { words };
            let mut said = AgySaid::new(words, print, Timestamp::UNIX_EPOCH, Vec::new());
            said.is_joined = word.starts_with('(');
            said.turn = (!word.ends_with('?')).then_some(AgyTurnKept {
                ended_at: Timestamp::UNIX_EPOCH,
                reason: TurnEndReason::Stopped,
                tokens: None,
                notice: None,
            });
            if words == "+" {
                said.after = Some("step-3".to_owned());
                said.cut = Some(AgyCut {
                    step: "step-5".to_owned(),
                    after: Some("step-3".to_owned()),
                    thought: String::new(),
                    text: "picture".to_owned(),
                });
            }
            if words == "b" {
                said.cut = Some(AgyCut {
                    step: "step-3".to_owned(),
                    after: Some("step-1".to_owned()),
                    thought: "thought".to_owned(),
                    text: "half".to_owned(),
                });
            }
            said
        };
        let known: Vec<AgySaid> = kept.split_whitespace().map(keep).collect();
        let asked: Vec<&AgySaid> = known.iter().collect();
        let mut told = told(told_as);
        let found: Vec<Option<usize>> = told
            .iter()
            .filter_map(|one| match one {
                Told::Asked(words) => Some(known.iter().position(|said| said.id == *words)),
                Told::Said { .. } | Told::Call(_) => None,
            })
            .collect();
        put_back(&mut told, &found, &asked, &HashMap::new(), &known, is_cut);
        shown(&told)
    }

    #[test]
    fn stands_at_the_end_of_its_turn() {
        let of = |told: &str| after(told, "a b c", false);
        assert_eq!(of(">a one@1 >b"), ">a one >b ~thought half");
        assert_eq!(of(">a one@1 >b >c two@5"), ">a one >b ~thought half >c two");
        assert_eq!(
            of(">a one@1 >b >theirs two@5"),
            ">a one >b ~thought half >theirs two"
        );
        // The error that ended the turn came behind it.
        assert_eq!(
            of(">a one@1 >b !broken@4 >c two@6"),
            ">a one >b ~thought half !broken >c two"
        );
        let joined = after(">a one@1 >b >j >c", "a b (j) c", false);
        assert_eq!(joined, ">a one >b >j ~thought half >c");
        // What `agy` told before it goes by another name in a copy.
        assert_eq!(
            of(">a one@0 >b two@2 !broken@4 >c"),
            ">a one >b two ~thought half !broken >c"
        );
    }

    /// Nothing is told of those, so that what came of them stands right behind the turn before.
    #[test]
    fn stands_before_what_came_of_pictures_alone() {
        let of = |told: &str| after(told, "a b + c", false);
        assert_eq!(
            of(">a one@1 >b six@6 >c"),
            ">a one >b ~thought half picture six >c"
        );
        assert_eq!(of(">a one@1 >b >c"), ">a one >b ~thought half picture >c");
        assert_eq!(of(">a one@1"), ">a one");
    }

    #[test]
    fn agys_own_word_on_it_is_the_better_one() {
        let of = |told: &str| after(told, "a b c", false);
        assert_eq!(of(">a one@1 >b ~why@3 part@3 >c"), ">a one >b ~why part >c");
        assert_eq!(of(">a one@1 >b ~why@3 >c"), ">a one >b ~why half >c");
    }

    /// The program went on without the app, and its request failed in the midst of the step: it asks
    /// once more, and the model says all of it again in another one.
    #[test]
    fn what_was_said_once_more_is_not_there_twice() {
        let of = |told: &str, kept: &str| after(told, kept, false);
        assert_eq!(of(">a one@1 >b whole@5 >c", "a b? c"), ">a one >b whole >c");
        assert_eq!(
            of(">a one@1 >b >c two@5", "a b? c"),
            ">a one >b ~thought half >c two"
        );
        assert_eq!(
            of(">a one@1 >b !broken@4 >c", "a b? c"),
            ">a one >b ~thought half !broken >c"
        );
        // That may as well be of the pictures behind it.
        assert_eq!(
            of(">a one@1 >b six@6 >c", "a b? + c"),
            ">a one >b ~thought half picture six >c"
        );
    }

    /// Somebody went back in a terminal, or this is a copy from before it.
    #[test]
    fn goes_with_its_message() {
        assert_eq!(after(">a one@1", "a b c", false), ">a one");
        assert_eq!(after(">a one@1 >c", "a b c", true), ">a one >c");
        assert_eq!(after("", "a b c", false), "");
        // The copy ends with it.
        assert_eq!(
            after(">a one@1 >b", "a b c", true),
            ">a one >b ~thought half"
        );
    }
}
