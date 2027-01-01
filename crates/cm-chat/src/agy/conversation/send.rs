//! Messages on their way: into a turn of their own once nothing runs, or into the turn that runs.
//! A message is a request that `agy` answers when its turn is over; one that comes while another
//! is not answered yet takes over the turn, and the first is answered at once.

use std::collections::BTreeMap;

use cm_chat_proto::{ChatImage, ImageType, ItemBody, notice};
use serde_json::Value;

use super::AgyConversation;
use super::link::Ask;
use super::timers::Purpose;
use super::turns::How;
use crate::agy::failure::Failure;
use crate::agy::kept::AgySaid;
use crate::agy::rows::item_of;
use crate::agy::wire::{Refused, text};
use crate::agy::{AgyRequest, ours, plan, slash};
use crate::codex::RELAYED_KEY;
use crate::conversation::items::Entry as Row;
use crate::conversation::queue::{Batch, Entry, images_bytes};
use crate::translate::user_body;

/// The ids of the rows of messages: this and a number.
pub(super) const SAID: &str = "said-";
/// `agy` turns down a picture it cannot read at once, and the relay a message that nothing would
/// guard.
const SHOW_MS: u64 = 1_000;

/// A message the program was given.
#[derive(Debug, Clone)]
pub(super) struct Sent {
    /// The number of the request.
    pub(super) ask: u64,
    pub(super) entries: Vec<Entry>,
    /// What it said, as one message.
    pub(super) words: String,
    images: Vec<ChatImage>,
    /// By its row's id.
    pub(super) kept: AgySaid,
    row: ItemBody,
    reference: Option<String>,
    /// It went into a turn that ran.
    pub(super) is_steer: bool,
    /// The model had nothing to do as it came, and reads it for sure.
    pub(super) is_read_at_once: bool,
    /// It was not to: the model did something by itself just before it read this.
    pub(super) begins_turn: bool,
    /// It stands in the conversation.
    pub(super) is_shown: bool,
    /// The model has said or done something since it had it.
    pub(super) is_heard: bool,
}

impl Sent {
    pub(super) fn bytes(&self) -> usize {
        let entries: usize = self.entries.iter().map(Entry::bytes).sum();
        entries + self.words.len() + images_bytes(&self.images)
    }

    pub(super) fn is_persons(&self) -> bool {
        self.entries.iter().any(|entry| entry.is_person)
    }
}

/// Its row. What the app itself says for another conversation is nobody's words.
pub(crate) fn row_of_message(
    keys: &[String],
    words: &str,
    images: Vec<ChatImage>,
    is_queued: bool,
) -> ItemBody {
    if images.is_empty() && plan::is_yes(words) {
        return plan::yes();
    }
    let mut body = user_body(words, images, is_queued);
    if let ItemBody::User { is_automatic, .. } = &mut body {
        *is_automatic |= keys.iter().any(|key| key.starts_with(RELAYED_KEY));
    }
    body
}

/// A fork that is to leave the message `entry` out goes back to `before`: whoever sees the message
/// may ask for one, and to go back there.
pub(crate) fn refer(entry: &mut Row, before: Option<String>) {
    if let ItemBody::User { reference, .. } = &mut entry.item.body {
        reference.clone_from(&before);
    }
    entry.reference = before;
    plan::finish_yes(entry);
}

fn media_type(image: &ChatImage) -> &'static str {
    match image.media_type {
        ImageType::Jpeg => "image/jpeg",
        ImageType::Gif => "image/gif",
        ImageType::Webp => "image/webp",
        ImageType::Png | ImageType::Unknown => "image/png",
    }
}

/// What the relay says of an image it cannot read, as the person is told it ([`notice::REASON`]).
fn why_not_read(reason: &str) -> &'static str {
    match reason {
        "content" => "format",
        "size" => "size",
        "gone" => "gone",
        _ => "storage",
    }
}

/// Which of the blocks `Invalid prompt: prompt[1]: image: …` is about, from 0.
fn refused_block(message: &str) -> Option<usize> {
    let (_, rest) = message.split_once("prompt[")?;
    let (index, rest) = rest.split_once(']')?;
    rest.contains("image").then(|| index.parse().ok())?
}

/// What goes with nothing else in its message.
fn goes_apart(entry: &Entry) -> bool {
    !may_command(entry) || plan::is_yes(&entry.text)
}

/// Whether it may begin with a command: neither what the app says by itself nor what comes from
/// another conversation is meant as one.
fn may_command(entry: &Entry) -> bool {
    entry.is_person && !entry.key.starts_with(RELAYED_KEY)
}

impl AgyConversation {
    /// Whether what waits first, and so all behind it, goes only once the person says so.
    pub(super) fn is_kept_for_person(&self) -> bool {
        self.queue.is_head_failed() || self.queue.is_head_held()
    }

    /// Hands over what goes next.
    pub(super) fn pump(&mut self) {
        if !self.is_open() || self.is_closing || self.stopping.is_some() {
            return;
        }
        self.message_goes_first();
        self.makes_way();
        let is_steer = self.turn.is_running();
        if !is_steer {
            if self.waits_for_look() {
                return;
            }
            self.tell_settings();
        } else if self.controls.is_unheard() {
            // It was to be planned, and the person did not say how it goes on: once the turn is
            // over there is another look.
            return;
        }
        if !self.handed.is_empty() && self.controls.is_settled() {
            self.hand_over_again();
            return;
        }
        let is_held_up = (!is_steer && !self.controls.is_settled()) || self.is_kept_for_person();
        if is_held_up || (is_steer && !self.takes_steer()) {
            return;
        }
        if let Some(batch) = self.queue.take_batch_apart(goes_apart) {
            self.hand_over(batch, true, is_steer);
        }
    }

    pub(super) fn next_said_id(&mut self) -> String {
        let id = format!("{SAID}{}", self.next_said);
        self.next_said += 1;
        self.free_id(&id)
    }

    pub(super) fn hand_over(&mut self, batch: Batch, is_queued: bool, is_steer: bool) {
        let id = self.next_said_id();
        self.hand_over_as(id, batch, is_queued, is_steer);
    }

    /// Something of `entries` is the app's own, or may be: that it did not go nobody would read.
    pub(super) fn may_be_apps(&self, entries: &[Entry]) -> bool {
        let mut entries = entries.iter();
        entries.any(|entry| !entry.is_person || self.restored.contains(&entry.id))
    }

    pub(super) fn hand_over_as(
        &mut self,
        id: String,
        batch: Batch,
        is_queued: bool,
        is_steer: bool,
    ) {
        let Batch {
            entries,
            text: words,
            images,
        } = batch;
        let shown = self.items.get(&id).map(|entry| entry.item.order);
        let mut kept = AgySaid::new(&id, &words, self.now, images.clone());
        kept.keys = entries.iter().map(|entry| entry.key.clone()).collect();
        kept.is_joined = is_steer;
        kept.is_untold = words.is_empty() && !self.controls.plans_next();
        kept.after.clone_from(&self.turn.last_told);
        let types: Vec<&str> = images.iter().map(media_type).collect();
        let is_meant = entries.first().is_none_or(may_command);
        let may_be_apps = self.may_be_apps(&entries);
        let guarded = slash::guarded(&words, is_meant);
        let asked = ours::prompt(&self.link.session, &guarded, &types);
        let ask = self.number(Ask::Prompt);
        let line = ours::request(ask, asked);
        let reference = (!is_steer).then(|| self.turn.reference_of_next()).flatten();
        if !is_steer {
            self.look_is_used();
            self.stream_is_over();
            self.plan_goes_on(&guarded);
            self.controls.turn_started();
            let attempts = self.attempts_under(&guarded);
            self.turn.begin(kept.clone(), self.now, attempts);
            self.turn.told_from = shown;
        }
        self.sent.push(Sent {
            ask,
            entries,
            row: row_of_message(&kept.keys, &words, images.clone(), is_queued),
            words,
            images: images.clone(),
            kept: kept.clone(),
            reference,
            is_steer,
            is_read_at_once: is_steer && self.turn.is_resting(),
            begins_turn: false,
            is_shown: shown.is_some(),
            is_heard: false,
        });
        self.keep_said(kept);
        // The row of one for a turn that runs comes where the model reads it, and that of one
        // behind another without an answer once that has one: words may come before.
        let is_next = !is_steer && self.left.is_empty();
        let may_plan = self.controls.plans_next() || self.is_plan_late();
        if is_next && images.is_empty() && !may_plan {
            self.show_sent();
        } else if is_next && !(may_be_apps && may_plan) {
            // Not before it could be turned down. Where the relay looks for long the person reads
            // that theirs did not go. Nobody reads that of the app's own, which stands there once
            // the model has it, and waits again where it is turned down however late.
            self.start_timer(Purpose::Show, SHOW_MS);
        }
        self.request(if images.is_empty() {
            AgyRequest::Send(line)
        } else {
            AgyRequest::SendWithImages { line, images }
        });
    }

    /// The turn was over just as a message went into it, which begins one of its own: it failed,
    /// or the model did something by itself. A stop that was asked for since is for that one.
    pub(super) fn goes_on_with_next(&mut self) {
        let mut behind = std::mem::take(&mut self.sent);
        let was_apart = behind.first().is_some_and(|sent| sent.begins_turn);
        let stopping = self.stopping.take();
        let is_closing = std::mem::take(&mut self.is_closing);
        self.finish_with(How::Done, was_apart);
        self.is_closing = is_closing;
        let Some(first) = behind.first_mut() else {
            return;
        };
        first.is_steer = false;
        first.kept.is_joined = false;
        first.kept.after.clone_from(&self.turn.last_told);
        if std::mem::take(&mut first.begins_turn) {
            first.reference = self.turn.reference_of_next();
        }
        let kept = first.kept.clone();
        let words = first.words.clone();
        self.keep_said(kept.clone());
        self.plan_goes_on(&words);
        self.controls.turn_started();
        let attempts = self.attempts_under(&words);
        self.turn.begin(kept, self.now, attempts);
        self.sent = behind;
        self.show_sent();
        self.goes_on_stopping(stopping);
    }

    /// The message the turn goes on with stands in the conversation from now on.
    pub(super) fn show_sent(&mut self) {
        self.timers.cancel(&Purpose::Show);
        let Some(sent) = self.sent.first_mut().filter(|sent| !sent.is_shown) else {
            return;
        };
        sent.is_shown = true;
        let mut entry = Row::new(item_of(&sent.kept.id, self.now, sent.row.clone()));
        refer(&mut entry, sent.reference.clone());
        if sent.is_steer {
            self.joined.insert(sent.kept.id.clone());
        }
        self.turn.has_messages = true;
        self.add_entry(entry, false);
    }

    /// The model says or does something new: it has the message the turn goes on with.
    pub(super) fn note_heard(&mut self) {
        self.link.has_run = true;
        if self.sent.first().is_some_and(|sent| sent.begins_turn) {
            // That one is still behind it.
            return;
        }
        self.show_sent();
        if let Some(sent) = self.sent.first_mut() {
            self.setup.is_unsure_told &= sent.is_heard;
            sent.is_heard = true;
        }
    }

    pub(super) fn image_failed(&mut self, image: &str, reason: &str) {
        let has_it = |sent: &Sent| sent.images.iter().any(|one| one.id == image);
        let Some(at) = self.sent.iter().position(has_it) else {
            return;
        };
        let sent = self.sent.remove(at);
        self.forget_ask(sent.ask);
        let place = sent.images.iter().position(|one| one.id == image);
        self.image_turned_down(sent, place, why_not_read(reason));
    }

    /// `sent` did not go because of its picture at `place`: it waits, and says so.
    fn image_turned_down(&mut self, sent: Sent, place: Option<usize>, reason: &str) {
        let count = sent.images.len();
        let place = place.map(|place| (notice::IMAGE.to_owned(), (place + 1).to_string()));
        let mut params: BTreeMap<String, String> = place.into_iter().collect();
        params.insert(notice::IMAGES.to_owned(), count.to_string());
        params.insert(notice::REASON.to_owned(), reason.to_owned());
        if !sent.is_steer {
            self.turn_never_began();
        }
        self.add_told_notice(notice::IMAGE_FAILED, params, None);
        self.comes_back(sent, true);
    }

    /// `agy` has nothing of `sent`, which waits again: one of the person's for them, and all of
    /// theirs behind it. One of the app's own that `is_failed` goes with whatever is said next.
    fn comes_back(&mut self, sent: Sent, is_failed: bool) {
        self.never_taken(&sent);
        let is_persons = sent.is_persons();
        if is_persons && self.queue.has_person() {
            // What is urgent by now was said behind it. A command goes into no turn.
            let entries = sent.entries.iter();
            let entries = entries.filter(|entry| !slash::needs_own_turn(&entry.text));
            self.urgent.extend(entries.map(|entry| entry.id.clone()));
        }
        self.queue.put_back(sent.entries, is_persons || is_failed);
        if is_persons {
            self.hold_persons();
            self.persons_did_not_go();
        }
    }

    /// A message of the person's was to go, and waits for them: behind a stop the app's own had
    /// the person's next word with that, and only a plan that is open keeps them.
    pub(super) fn persons_did_not_go(&mut self) {
        if !self.plans.is_waiting() {
            self.queue.release_held();
        }
    }

    pub(super) fn on_prompt_answered(&mut self, id: u64, outcome: Result<&Value, Refused<'_>>) {
        if self.is_left_answered(id, outcome) {
            return;
        }
        if outcome.is_ok() {
            // Those before it have theirs, heard or not.
            self.left.clear();
            let mut sent = self.sent.iter();
            if sent.any(|sent| sent.begins_turn && sent.ask == id) {
                self.goes_on_with_next();
            }
        }
        let Some(at) = self.sent.iter().position(|sent| sent.ask == id) else {
            return;
        };
        let is_last = self.sent.len() == 1;
        let sent = self.sent[at].clone();
        match outcome {
            Err(refused) => {
                self.sent.remove(at);
                self.on_refused(sent, refused, is_last);
            }
            Ok(answer) if is_last => self.on_turn_answered(answer),
            Ok(answer) => {
                self.sent.remove(at);
                if at == 0 {
                    // The turn goes on under the one behind it.
                    self.turn.taken_over(answer);
                } else if text(answer, "stopReason") == Some("cancelled") {
                    self.not_heard(sent);
                }
            }
        }
    }

    fn on_refused(&mut self, sent: Sent, refused: Refused<'_>, is_last: bool) {
        let block = refused_block(refused.message).filter(|_| !sent.images.is_empty());
        if refused.is_unguarded() || refused.is_unsure() {
            self.unguarded(sent, refused);
        } else if let Some(block) = block.filter(|_| !sent.is_shown) {
            // The words stand before the pictures.
            let place = block.checked_sub(usize::from(!sent.words.is_empty()));
            let place = place.filter(|place| *place < sent.images.len());
            self.image_turned_down(sent, place, "format");
        } else if sent.is_steer {
            // Not into this turn: it goes once that is over, and `agy` keeps nothing of it.
            self.turn.shut();
            let mut sent = sent;
            sent.kept.never_read();
            self.not_heard(sent);
            self.was_over_before();
        } else if is_last && block.is_some() {
            self.stands_unsent(sent, refused);
        } else if is_last {
            self.sent.push(sent);
            self.keep_words();
            self.finish_turn(How::Failed(Failure::refused(refused)));
        }
    }

    /// `agy` was not given `sent`, as nothing would keep a plan from changing files, or nobody could
    /// tell: it waits until the person sends it again. Where the plugin stays off that is in another mode.
    /// One of the app's own waits for the person's word then, and is tried again else.
    fn unguarded(&mut self, sent: Sent, refused: Refused<'_>) {
        let is_steer = sent.is_steer;
        // It plans, and nobody here knew: at once it would be turned down over and over.
        let is_elsewhere = refused.is_unguarded()
            && !is_steer
            && !self.controls.is_planning()
            && !self.controls.plans_next();
        if is_elsewhere {
            self.controls.tell_mode_again();
        }
        let is_for_later = refused.is_unsure() || is_elsewhere;
        let goes_again = is_for_later && !self.is_stopped_by_person();
        if is_steer || !sent.is_shown {
            if !is_steer {
                self.turn_never_began();
            }
            let is_persons = sent.is_persons();
            if goes_again && self.may_be_apps(&sent.entries) {
                self.try_later(&sent.entries);
            }
            self.comes_back(sent, is_for_later);
            self.is_kept_for_mode |= is_persons;
            if is_steer && refused.is_unguarded() {
                // Nor would it take that for as long as it plans.
                self.turn.shut();
            }
        } else {
            // The look took long. Nothing came of it where it stands.
            self.stands_unsent(sent, refused);
        }
        if refused.is_unguarded() {
            self.plugin_is_off(true);
            self.tell_plugin_off();
        } else {
            self.tell_plugin_unsure();
        }
        if is_steer {
            self.was_over_before();
        }
    }

    /// `agy` has nothing of `sent`, which stands in the conversation by now and says so there: the
    /// same words in the conversation's past are another message's.
    fn stands_unsent(&mut self, mut sent: Sent, refused: Refused<'_>) {
        sent.kept.never_read();
        if let Some(running) = self.turn.running_mut() {
            running.kept.never_read();
        }
        self.sent.insert(0, sent);
        self.keep_words();
        self.finish_turn(How::Failed(Failure::refused(refused)));
    }

    /// A message was not put into the turn that runs. Where the one before had its answer, that
    /// was the end of it.
    fn was_over_before(&mut self) {
        if self.sent.is_empty() && self.turn.is_passed_on() {
            self.is_over_unsaid();
        }
    }

    /// `agy` had `sent` in the middle of a turn that broke off, and will not answer it any more:
    /// it goes once more, before what was said since. In the conversation's past it stands twice
    /// from then on.
    pub(super) fn not_heard(&mut self, sent: Sent) {
        self.keep_unheard(&sent);
        self.queue.put_before_own(sent.entries);
    }

    /// `agy` would not have it, or was never given it: the same words in the conversation's past
    /// are another message's.
    fn never_taken(&mut self, sent: &Sent) {
        let mut kept = sent.kept.clone();
        kept.is_unheard = true;
        kept.is_untold |= sent.words.is_empty();
        kept.never_read();
        self.keep_said(kept);
    }

    fn keep_unheard(&mut self, sent: &Sent) {
        let mut kept = sent.kept.clone();
        kept.is_unheard = true;
        self.keep_said(kept);
    }

    /// Told once more under an id that is known, it takes the place of what was.
    pub(super) fn keep_said(&mut self, said: AgySaid) {
        match self.said.iter_mut().rev().find(|one| one.id == said.id) {
            Some(known) => *known = said.clone(),
            None => self.said.push(said.clone()),
        }
        self.out.said.push(said);
    }

    pub(super) fn sent_bytes(&self) -> usize {
        self.sent.iter().map(Sent::bytes).sum()
    }
}

#[cfg(test)]
mod tests {
    use pretty_assertions::assert_eq;

    use super::*;

    #[test]
    fn a_picture_that_is_turned_down_is_known_by_its_place() {
        let message = "Invalid prompt: prompt[2]: image: unknown format";
        assert_eq!(refused_block(message), Some(2));
        assert_eq!(
            refused_block("Invalid prompt: prompt[0]: text: empty"),
            None
        );
        assert_eq!(refused_block("Empty prompt"), None);
    }
}
