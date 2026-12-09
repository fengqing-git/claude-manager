//! A person's message during a turn, until Claude reads it. In a conversation whose person is
//! answered at once ([`PersonMessages::AtOnce`]: a goal's 駕駛員) it never waits for the turn's end:
//!
//! 1. It goes into the CLI's box and is entered at once, ahead of the daemon's own messages; the
//!    CLI queues it and folds it into the turn at its next step ([`super::delivery`]).
//! 2. Unread [`BACKGROUND_AFTER_MS`] after its Enter while a foreground command or subagent runs:
//!    the CLI's own key moves that to the background (Ctrl+B), once for each message. Nothing is
//!    lost, and the turn goes on at once with a step that reads the message.
//! 3. Unread [`INTERRUPT_AFTER_MS`] after its Enter, or [`INTERRUPT_WORDS_AFTER_MS`] while Claude
//!    only thinks or writes: the turn is stopped, with a note for the model that says why
//!    ([`NOTE`]), and the message is the next turn's prompt, exactly once, whatever the CLI did
//!    with what it had queued ([`settle`]). Once for each message.
//!
//! Neither happens while a card, a question, a menu or a confirmation holds the terminal, or
//! while the CLI compacts: the clocks stand still meanwhile. A turn is not cut while one of the
//! crew's own calls runs ([`KEPT_WHOLE`]), nor while a step that may read the message has put out
//! nothing yet, within bounds.
//!
//! After a stop the daemon's own messages start no turn until the person speaks ([`held`]).
//!
//! A conversation with [`PersonMessages::NextStep`] (a task's member) has step 1 alone.
//!
//! **Read** means, as well as it can be known:
//!
//! - The CLI's own word: the plugin saw the row that folds the prompt into the running turn
//!   (`session.append`, an attachment named `queued_command`), or the row of a turn's own prompt
//!   (`user_read`). The prompt's submission (`user`) is no such word: it comes with the Enter.
//! - Else the first output (text, thinking, a tool call) of a step that began after the Enter:
//!   the CLI folds what it queued into a turn before it makes the next request, so such a step
//!   has read it. Where steps are not told, the first output once every call that ran at the
//!   Enter has ended.
//! - In a turn that began after the Enter only the CLI's own word counts, or a look at the box:
//!   the turn may be another prompt's.
//!
//! Until then the message is on the queue's list with its [`QueuedStage`]; once read it is a row
//! of the conversation.

mod held;
mod ladder;
mod settle;

use cm_chat_proto::{
    ChatImage, ItemBody, QueuedMessage, QueuedStage, Timestamp, ToolState, limits::queue_preview,
};

use super::items::Entry as Item;
use super::queue::{Batch, Entry};
use super::{Conversation, PersonMessages, new_item};
use crate::translate::user_body;

/// Unread this long after its Enter: what runs in the foreground is moved to the background.
pub(super) const BACKGROUND_AFTER_MS: u64 = 2_000;
/// A command takes the CLI's key only once it ran this long.
pub(super) const BACKGROUND_RAN_MS: u64 = 2_500;
/// Unread this long after its Enter: the turn is stopped.
pub(super) const INTERRUPT_AFTER_MS: u64 = 12_000;
/// The same while no call runs: what was written so far stays in the conversation.
pub(super) const INTERRUPT_WORDS_AFTER_MS: u64 = 6_000;
/// However long a step that may read it puts out nothing, the turn is stopped by then.
pub(super) const INTERRUPT_BY_MS: u64 = 30_000;
/// However long a call that is kept whole runs, the turn is stopped by then.
pub(super) const KEPT_WHOLE_MS: u64 = 60_000;
/// A turn asked to stop has this long before it is asked again.
pub(super) const ABORT_WAIT_MS: u64 = 5_000;
pub(super) const MAX_ABORTS: u8 = 2;
/// After a turn's end the CLI has this long to go on by itself with what it had queued.
pub(super) const SETTLE_MS: u64 = 1_500;
/// The box holds none of it: the CLI has this long more.
pub(super) const ABSENT_MS: u64 = 2_500;
/// The plugin has this long to look at the box.
pub(super) const LOOK_MS: u64 = 5_000;

/// The CLI's own key for "move to the background", Ctrl+B.
pub(super) const BACKGROUND_KEY: &str = "\u{2}";
/// Calls a turn is not cut short in: the crew's own, such as a merge or a landing.
pub(super) const KEPT_WHOLE: &str = "mcp__crew__";
/// What the model reads beside the prompt after such a stop, and nobody sees.
pub(super) const NOTE: &str = "[Claude Manager: the turn was interrupted only so that you read \
    the user's message now. Answer it first, then go on with what you were doing, unless the \
    message says otherwise.]";

/// Words compared at most.
const MAX_WORDS_CHARS: usize = 300;
/// Words this short are only known as a line of their own.
const SHORT_WORDS_CHARS: usize = 24;

/// What entered during a turn by one Enter, until it is read.
#[derive(Debug, Clone)]
pub(super) struct Handed {
    entries: Vec<Entry>,
    /// As it was entered.
    text: String,
    is_person: bool,
    /// Its Enter, later by as long as the clocks stood still.
    at: Timestamp,
    /// The steps heard of by then.
    steps: u64,
    /// The main loop's calls that ran then.
    calls: Vec<String>,
    /// The CLI's word on what its box sent, shown once it is read.
    row: Option<(String, Vec<ChatImage>)>,
    is_pressed: bool,
    is_interrupted: bool,
    /// A turn began since: only the CLI's own word, or the box, says whether it was read.
    needs_proof: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct Interrupt {
    tries: u8,
}

/// What a turn's end left to find out.
#[derive(Debug, Clone, PartialEq, Eq)]
enum Settling {
    /// The CLI may go on by itself.
    Waiting,
    /// The plugin looks whether the box holds it.
    Looking { request: String, is_in_turn: bool },
    /// The box holds none of it, and no turn started yet.
    Absent,
}

#[derive(Debug, Clone, Default)]
pub(super) struct Reach {
    /// Oldest first.
    handed: Vec<Handed>,
    /// What runs is being moved to the background.
    is_backgrounding: bool,
    interrupt: Option<Interrupt>,
    settling: Option<Settling>,
    /// The message going in was read off the box once already, or is typed again: a turn that
    /// starts meanwhile may be its own.
    is_resubmitting: bool,
    /// The turn before was stopped, with nothing of the person's on its way.
    is_stopped: bool,
    is_compacting: bool,
    /// Since when the clocks stand still.
    held_since: Option<Timestamp>,
    /// When the ladder is looked at next, while a timer waits for it.
    due: Option<Timestamp>,
    steps: u64,
    /// Steps of the turn now.
    turn_steps: u64,
    step_at: Option<Timestamp>,
    has_output: bool,
}

impl Reach {
    /// The turn is being cut short for a message.
    pub(super) fn is_interrupting(&self) -> bool {
        self.interrupt.is_some()
    }

    pub(super) fn bytes(&self) -> usize {
        self.handed
            .iter()
            .map(|handed| {
                handed.text.len() + handed.entries.iter().map(Entry::bytes).sum::<usize>()
            })
            .sum()
    }

    /// What was handed and is not read, oldest first.
    pub(super) fn entries(&self) -> impl Iterator<Item = &Entry> {
        self.handed.iter().flat_map(|handed| &handed.entries)
    }

    /// Nothing goes into the box while the plugin looks at it.
    pub(super) fn is_looking(&self) -> bool {
        matches!(self.settling, Some(Settling::Looking { .. }))
    }

    /// The turn was asked to stop: what waits goes in once it did.
    pub(super) fn is_stopping(&self) -> bool {
        self.interrupt.is_some()
    }

    fn stage(&self, handed: &Handed) -> QueuedStage {
        if self.is_compacting {
            QueuedStage::Compacting
        } else if self.interrupt.is_some() || (handed.is_interrupted && self.settling.is_some()) {
            QueuedStage::Interrupting
        } else if self.is_backgrounding && handed.is_pressed {
            QueuedStage::Backgrounding
        } else {
            QueuedStage::Handed
        }
    }

    /// The person's messages that were handed, as viewers see them.
    pub(super) fn view(&self) -> Vec<QueuedMessage> {
        self.handed
            .iter()
            .filter(|handed| handed.is_person)
            .flat_map(|handed| {
                let stage = self.stage(handed);
                handed.entries.iter().map(move |entry| QueuedMessage {
                    id: entry.id.clone(),
                    key: entry.key.clone(),
                    text: queue_preview(&entry.text).to_owned(),
                    images: entry.images.clone(),
                    is_failed: false,
                    stage: Some(stage),
                })
            })
            .collect()
    }

    fn has_person(&self) -> bool {
        self.handed.iter().any(|handed| handed.is_person)
    }
}

/// A row's words, spaces as single ones and images left out, cut.
fn words_of(text: &str) -> String {
    let mut words = String::new();
    for word in text.split_whitespace() {
        if words.chars().count() >= MAX_WORDS_CHARS {
            break;
        }
        if !words.is_empty() {
            words.push(' ');
        }
        words.push_str(word);
    }
    words.chars().take(MAX_WORDS_CHARS).collect()
}

/// Whether row `row` holds what was entered as `text`.
fn holds(row: &str, text: &str) -> bool {
    let words = words_of(text);
    if words.is_empty() {
        return false;
    }
    if words.chars().count() >= SHORT_WORDS_CHARS {
        let row = row.split_whitespace().collect::<Vec<_>>().join(" ");
        return row.contains(&words);
    }
    let is_line = |line: &str| words_of(line) == words;
    words_of(row) == words || row.lines().any(is_line)
}

impl Conversation {
    /// What enters now goes into a turn under way and is followed until it is read.
    pub(super) fn is_followed(&self, entries: &[Entry]) -> bool {
        self.turn.is_running
            && entries.iter().any(|entry| {
                entry.is_next_step
                    && match self.person {
                        PersonMessages::AfterTurn => false,
                        PersonMessages::NextStep => entry.is_person,
                        PersonMessages::AtOnce => true,
                    }
            })
    }

    pub(super) fn note_handed(&mut self, entries: Vec<Entry>, text: String) {
        let is_person = entries.iter().any(|entry| entry.is_person);
        if !is_person {
            self.tell_own_words(&text);
        }
        let calls = self.running_calls().map(|(id, ..)| id.to_owned()).collect();
        self.reach.handed.push(Handed {
            entries,
            text,
            is_person,
            at: self.now,
            steps: self.reach.steps,
            calls,
            row: None,
            is_pressed: false,
            is_interrupted: false,
            needs_proof: false,
        });
    }

    /// An Enter was pressed: what went in again did.
    pub(super) fn entered(&mut self) {
        self.reach.is_resubmitting = false;
    }

    /// The main loop's calls that run, with their tool, input and when they started.
    fn running_calls(
        &self,
    ) -> impl Iterator<Item = (&str, &str, Option<&serde_json::Value>, Timestamp)> {
        self.items
            .iter()
            .filter_map(|entry| match &entry.item.body {
                ItemBody::Tool(call) if call.state == ToolState::Running => Some((
                    entry.item.id.as_str(),
                    call.name.as_str(),
                    call.input.as_ref(),
                    entry.item.at,
                )),
                _ => None,
            })
    }

    /// When the last of the main loop's calls ended.
    fn last_call_ended(&self) -> Option<Timestamp> {
        self.items
            .iter()
            .filter_map(|entry| match &entry.item.body {
                ItemBody::Tool(call) => call.ended_at,
                _ => None,
            })
            .max()
    }

    /// The CLI says its box sent `text`: one that was handed is shown once it is read. With no
    /// turn under way it begins one with it.
    pub(super) fn holds_row(&mut self, text: &str, images: &[ChatImage]) -> bool {
        if !self.turn.is_running {
            self.reach
                .handed
                .retain(|handed| !holds(text, &handed.text));
            return false;
        }
        let mut is_known = false;
        for handed in &mut self.reach.handed {
            if !holds(text, &handed.text) {
                continue;
            }
            is_known = true;
            if handed.row.is_none() {
                handed.row = Some((text.to_owned(), images.to_vec()));
                break;
            }
        }
        is_known
    }

    /// The CLI's own word that Claude reads `row` now.
    pub(super) fn reach_read(&mut self, row: &str) {
        self.take_read(|handed, _| holds(row, &handed.text));
    }

    /// The session file holds a prompt that begins with `beginning`: a turn's own.
    pub(super) fn reach_referred(&mut self, beginning: &str) {
        let beginning = words_of(beginning);
        self.take_read(|handed, _| {
            !beginning.is_empty() && words_of(&handed.text).starts_with(&beginning)
        });
    }

    pub(super) fn reach_step(&mut self) {
        self.reach.steps += 1;
        self.reach.turn_steps += 1;
        self.reach.step_at = Some(self.now);
        self.reach.has_output = false;
        self.reach.is_compacting = false;
    }

    /// The main loop put something out: a step that began after a message's Enter has read it.
    pub(super) fn reach_output(&mut self) {
        self.reach.is_compacting = false;
        self.queue.release_held();
        if std::mem::replace(&mut self.reach.has_output, true) && self.reach.turn_steps > 0 {
            return;
        }
        if self.reach.handed.is_empty() {
            return;
        }
        let running: Vec<String> = self.running_calls().map(|(id, ..)| id.to_owned()).collect();
        self.take_read(|handed, reach| {
            if handed.needs_proof {
                false
            } else if reach.turn_steps > 0 {
                reach.steps > handed.steps
            } else {
                !handed.calls.is_empty() && handed.calls.iter().all(|call| !running.contains(call))
            }
        });
        self.look_for_unproved();
    }

    pub(super) fn reach_compact(&mut self, is_on: bool) {
        self.reach.is_compacting = is_on;
    }

    /// Whether the CLI compacts the conversation now.
    pub fn is_compacting(&self) -> bool {
        match &self.successor {
            Some(successor) => successor.is_compacting(),
            None => self.reach.is_compacting,
        }
    }

    /// Those that were read are rows of the conversation from now on.
    fn take_read(&mut self, is_read: impl Fn(&Handed, &Reach) -> bool) {
        let read: Vec<bool> = self
            .reach
            .handed
            .iter()
            .map(|handed| is_read(handed, &self.reach))
            .collect();
        if !read.contains(&true) {
            return;
        }
        let mut read = read.into_iter();
        let (taken, left) = std::mem::take(&mut self.reach.handed)
            .into_iter()
            .partition(|_| read.next().unwrap_or(false));
        self.reach.handed = left;
        for handed in taken {
            self.show_row(handed);
        }
        if self.reach.handed.is_empty() && self.reach.settling.take().is_some() {
            // Its turn is on its way.
            self.timers.cancel(super::timers::Purpose::Settle);
            if !self.turn.is_running {
                self.note_handover();
            }
        }
        if !self.reach.has_person() {
            self.reach.is_backgrounding = false;
        }
    }

    fn show_row(&mut self, handed: Handed) {
        let Some((text, images)) = handed.row else {
            return;
        };
        self.add_user(&text, images, true, false);
    }

    pub(super) fn add_user(
        &mut self,
        text: &str,
        images: Vec<ChatImage>,
        from_queue: bool,
        is_nobodys: bool,
    ) {
        let mut body = user_body(text, images, from_queue);
        if let ItemBody::User { is_automatic, .. } = &mut body {
            *is_automatic = is_nobodys;
        }
        let id = self.next_item_id("user");
        let mut entry = Item::new(new_item(id, body));
        if let ItemBody::User {
            text_total: Some(_),
            ..
        } = &entry.item.body
        {
            entry.full = Some(text.to_owned());
        }
        self.add_item(entry);
    }

    /// The conversation or its `claude` is over: what was not read waits again.
    pub(super) fn abandon_reach(&mut self) {
        let handed = std::mem::take(&mut self.reach);
        let entries: Vec<Entry> = handed
            .handed
            .into_iter()
            .flat_map(|handed| handed.entries)
            .collect();
        self.queue.put_back(entries, false);
    }

    /// The batch that goes in again after a turn's end, the person's first.
    fn batch_again(&mut self) -> Option<Batch> {
        let (person, others): (Vec<Handed>, Vec<Handed>) = std::mem::take(&mut self.reach.handed)
            .into_iter()
            .partition(|handed| handed.is_person);
        let handed: Vec<Handed> = person.into_iter().chain(others).collect();
        let images: Vec<ChatImage> = handed
            .iter()
            .flat_map(|handed| &handed.entries)
            .flat_map(|entry| entry.images.clone())
            .collect();
        let text = handed
            .iter()
            .map(|handed| handed.text.as_str())
            .collect::<Vec<_>>()
            .join("\n\n");
        let entries: Vec<Entry> = handed
            .into_iter()
            .flat_map(|handed| handed.entries)
            .collect();
        (!entries.is_empty()).then_some(Batch {
            entries,
            text,
            images,
        })
    }
}
