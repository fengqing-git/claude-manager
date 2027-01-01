//! What `session/load` tells of a conversation, as the rows it was while it ran. `agy` says it all
//! again: each message without a name or a time, the tools as they ended, and none of what a turn
//! took or how it went. What this app kept of the messages ([`AgySaid`]) fills that in.

use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};

use cm_chat_proto::desktop::DesktopPlanItem;
use cm_chat_proto::limits::bound_text;
use cm_chat_proto::{FileChange, ItemBody, Timestamp, ToolCall, ToolState, TurnEndReason, notice};
use serde_json::Value;

use super::cut::put_back;
use super::matching::{Asked, Before, matched};
use super::times::AgyTimes;
use crate::agy::BEGINNING;
use crate::agy::call::Call;
use crate::agy::conversation::{end_ids, refer, row_id, row_of_message, words_of};
use crate::agy::failure::{Failure, is_marked};
use crate::agy::kept::{AgyNotice, AgySaid, AgyTurnKept, print_of};
use crate::agy::plan::{self, Change, Draft, behind_plan};
use crate::agy::rows::{Left, has_own_file, is_quiet, item_of, row_of};
use crate::agy::sessions;
use crate::agy::slash::{is_cut_after, unguarded};
use crate::agy::steps::list_of;
use crate::agy::wire::{Update, step_name, step_number, text};
use crate::conversation::BlockKind;
use crate::conversation::items::Entry;
use crate::conversation::turn::{millis_between, note_change};

#[derive(Debug)]
pub(super) enum Told {
    Asked(String),
    Said {
        kind: BlockKind,
        step: Option<String>,
        text: String,
    },
    Call(Box<Call>),
}

impl Told {
    /// What `agy` calls it, where it has a name for it.
    pub(super) fn name(&self) -> Option<&str> {
        match self {
            Self::Asked(_) => None,
            Self::Said { step, .. } => step.as_deref(),
            Self::Call(call) => Some(&call.id),
        }
    }

    /// The number of a step of the model's; `Some(None)` for a message, which is told without one.
    fn step(&self) -> Option<Option<u64>> {
        match self {
            Self::Asked(_) => Some(None),
            Self::Said { step, .. } => step.as_deref().and_then(step_number).map(Some),
            Self::Call(_) => None,
        }
    }
}

/// Gathers what is told until the answer says that this was all.
#[derive(Debug, Default)]
pub(crate) struct Reader {
    told: Vec<Told>,
    /// The latest call of each id.
    calls: HashMap<String, usize>,
    /// The names of the conversation's servers.
    servers: Vec<String>,
    /// About how much all of it takes.
    bytes: usize,
    /// The model's list of what it has to do, as it left that.
    plan: Vec<DesktopPlanItem>,
    /// The files of `agy`'s own that were written, by the calls that did.
    changes: HashMap<String, Change>,
}

/// What this app knows of the conversation beside.
pub(crate) struct Known<'a> {
    pub(crate) said: &'a [AgySaid],
    /// Of the `send`s the program was given and nobody heard an answer to.
    pub(crate) unanswered: &'a HashSet<String>,
    /// The conversation is another one's up to a message that is left out.
    pub(crate) is_cut: bool,
    /// Of its steps, where somebody read them: a message that nobody kept anything of is then kept
    /// from now on.
    pub(crate) times: AgyTimes,
}

/// A conversation's past, as it is taken up.
#[derive(Debug, Default)]
pub(crate) struct Read {
    /// The rows of each turn, oldest first.
    pub(crate) turns: Vec<Vec<Entry>>,
    /// Those of what was kept that are in it.
    pub(crate) said: Vec<AgySaid>,
    /// The names of those that are in it, and went once more as another one.
    pub(crate) unheard: BTreeSet<String>,
    /// The messages that went into a turn that ran.
    pub(crate) joined: BTreeSet<String>,
    /// `agy` has something of it.
    pub(crate) is_there: bool,
    /// The last step the model said, in its last turn.
    pub(crate) last_step: Option<u64>,
    /// The last step or call that was told, as `agy` calls it.
    pub(crate) last_told: Option<String>,
    pub(crate) plan: Vec<DesktopPlanItem>,
    /// The row of the plan it ends with, if it does.
    pub(crate) open_plan: Option<String>,
}

impl Reader {
    pub(crate) fn new(servers: &[String]) -> Self {
        Self {
            servers: servers.to_vec(),
            ..Self::default()
        }
    }

    pub(crate) fn bytes(&self) -> usize {
        self.bytes
            + self.told.len() * std::mem::size_of::<Told>()
            + self.calls.len() * std::mem::size_of::<Call>()
    }

    pub(crate) fn take(&mut self, update: Update<'_>) {
        if let Update::Asked(words) | Update::Said { text: words, .. } = update {
            self.bytes += words.len();
        }
        match update {
            Update::Asked(words) => match self.told.last_mut() {
                Some(Told::Asked(before)) if is_cut_after(before, words) => before.push_str(words),
                _ => self.told.push(Told::Asked(words.to_owned())),
            },
            Update::Said { kind, step, text } => {
                if let Some(Told::Said {
                    kind: of,
                    step: from,
                    text: before,
                }) = self.told.last_mut()
                    && *of == kind
                    && from.as_deref() == step
                {
                    before.push_str(text);
                    return;
                }
                self.told.push(Told::Said {
                    kind,
                    step: step.map(str::to_owned),
                    text: text.to_owned(),
                });
            }
            Update::Call(told) => self.take_call(told, true),
            Update::CallChanged(told) => self.take_call(told, false),
            Update::Usage(_)
            | Update::Title(_)
            | Update::Mode(_)
            | Update::Options(_)
            | Update::Commands(_) => {}
        }
    }

    fn take_call(&mut self, told: &Value, begins: bool) {
        let id = text(told, "toolCallId").unwrap_or_default();
        if let Some(change) = Change::read(told) {
            self.bytes += change.bytes();
            self.changes.insert(id.to_owned(), change);
        }
        let known = self.calls.get(id).and_then(|at| self.told.get_mut(*at));
        if let Some(Told::Call(call)) = known
            && !(begins && call.is_over())
        {
            let before = call.bytes();
            call.take(told, Timestamp::UNIX_EPOCH);
            if call.is_over() {
                if let Some(plan) = list_of(call) {
                    self.plan = plan;
                }
                call.shorten(&self.servers);
            }
            self.bytes = (self.bytes + call.bytes()).saturating_sub(before);
            return;
        }
        // A subagent's stand in its own conversation.
        let Some(mut call) = Call::new(told, Timestamp::UNIX_EPOCH) else {
            return;
        };
        if call.subagent().is_none() {
            if call.is_over() {
                if let Some(plan) = list_of(&call) {
                    self.plan = plan;
                }
                call.shorten(&self.servers);
            }
            self.bytes += call.bytes();
            self.calls.insert(call.id.clone(), self.told.len());
            self.told.push(Told::Call(Box::new(call)));
        }
    }

    pub(crate) fn finish(mut self, known: &Known<'_>) -> Read {
        let servers = std::mem::take(&mut self.servers);
        for told in &mut self.told {
            if let Told::Asked(words) = told {
                *words = unguarded(words);
            }
        }
        let (woken, asked): (Vec<&AgySaid>, Vec<&AgySaid>) =
            known.said.iter().partition(|said| said.woken.is_some());
        let mut woken: HashMap<&str, &AgySaid> = woken
            .into_iter()
            .filter_map(|said| Some((said.woken.as_deref()?, said)))
            .collect();
        let mut after = None;
        let mut before = Before::default();
        let mut messages = Vec::new();
        for told in &self.told {
            if let Told::Asked(words) = told {
                messages.push(Asked { words, after });
            }
            if let Some(name) = told.name() {
                before.note(name, messages.len());
                after = Some(name);
            }
        }
        let found = matched(&messages, &asked, known.unanswered, &before);
        put_back(
            &mut self.told,
            &found,
            &asked,
            &woken,
            known.said,
            known.is_cut,
        );
        let steps: Vec<Option<u64>> = self.told.iter().filter_map(Told::step).collect();
        let mut times = known.times.of_messages(&steps).into_iter();
        let mut hidden = self.places_of_untold(&found, &asked, known);
        let changes = std::mem::take(&mut self.changes);
        let mut writer = Writer::new(&servers, &known.times, changes);
        writer.read.is_there = !self.told.is_empty();
        writer.read.plan = std::mem::take(&mut self.plan);
        let last_told = self.told.iter().rev().find_map(Told::name);
        writer.read.last_told = last_told.map(str::to_owned);
        let mut found = found.into_iter();
        let count = self.told.len();
        let followed = self.told.iter().skip(1);
        let followed = followed.map(|told| !matches!(told, Told::Asked(_)));
        let mut followed: Vec<bool> = followed.chain([false]).collect();
        for at in hidden.keys().filter_map(|at| at.checked_sub(1)) {
            followed[at] = false;
        }
        for (at, told) in self.told.into_iter().enumerate() {
            for said in hidden.remove(&at).into_iter().flatten() {
                writer.message(
                    Some(said),
                    said.words.as_deref().unwrap_or_default(),
                    at,
                    None,
                    false,
                );
            }
            if let Some(said) = told.name().and_then(|name| woken.remove(name)) {
                writer.unasked(said);
            }
            let name = told.name().map(str::to_owned);
            match told {
                Told::Asked(words) => {
                    let said = found.next().flatten().map(|of| asked[of]);
                    let sent_at = times.next().flatten();
                    let rest = behind_plan(&words);
                    writer.is_next_planned = rest.is_some();
                    // What the person sent, where that is known, without what `agy` put before it.
                    let is_whole = said.is_none_or(|said| said.print == print_of(&words));
                    let words = rest.filter(|_| !is_whole).unwrap_or(&words);
                    writer.message(said, words, at, sent_at, followed[at]);
                }
                Told::Said { kind, step, text } => writer.said(kind, step.as_deref(), &text),
                Told::Call(call) => writer.call(&call),
            }
            writer.after = name.or(writer.after);
        }
        for said in hidden.remove(&count).into_iter().flatten() {
            writer.message(
                Some(said),
                said.words.as_deref().unwrap_or_default(),
                count,
                None,
                false,
            );
        }
        writer.finish()
    }

    /// Before which of what is told the messages belong that are not told: those that were
    /// pictures alone, and those `agy` never had.
    fn places_of_untold<'a>(
        &self,
        found: &[Option<usize>],
        kept: &[&'a AgySaid],
        known: &Known<'a>,
    ) -> BTreeMap<usize, Vec<&'a AgySaid>> {
        let asked = self.told.iter().enumerate();
        let asked = asked.filter(|(_, told)| matches!(told, Told::Asked(_)));
        // Which of those kept stands where, in order.
        let stands: Vec<(usize, usize)> = asked
            .zip(found)
            .filter_map(|((at, _), of)| Some(((*of)?, at)))
            .collect();
        let nothing = print_of("");
        let mut places: BTreeMap<usize, Vec<&AgySaid>> = BTreeMap::new();
        let mut from = 0;
        for (of, said) in kept.iter().copied().enumerate() {
            let may_be_untold = said.print == nothing || said.words.is_some();
            if !may_be_untold || said.is_unheard || found.contains(&Some(of)) {
                continue;
            }
            let before = stands.iter().rev().find(|(one, _)| *one < of);
            let after = stands.iter().find(|(one, _)| *one > of);
            from = from.max(before.map_or(0, |(_, at)| at + 1));
            let until = after.map_or(self.told.len(), |(_, at)| *at);
            let at = match &said.after {
                Some(name) => {
                    let last = self.told.iter().rposition(|told| told.name() == Some(name));
                    let Some(last) = last else {
                        // It belongs behind what this copy of the conversation has.
                        continue;
                    };
                    (last + 1).clamp(from, until.max(from))
                }
                None => from,
            };
            let is_unanswered = said.keys.iter().any(|key| known.unanswered.contains(key));
            let is_left_out = known.is_cut && at == self.told.len();
            if is_left_out || (at == until && is_unanswered) {
                // Not in this copy, or it goes again.
                continue;
            }
            places.entry(at).or_default().push(said);
            from = at;
        }
        places
    }
}

/// A turn as it is put together.
#[derive(Debug, Default)]
struct Written<'a> {
    said: Option<&'a AgySaid>,
    id: String,
    began_at: Timestamp,
    /// When its latest row was, as far as anybody knows.
    at: Timestamp,
    /// What is kept of its message from now on, by its place among the others.
    noted: Option<usize>,
    rows: Vec<Entry>,
    /// Its calls, by their rows' places.
    calls: Vec<(usize, Call)>,
    /// The words of its last row, while that is one that may be an error.
    marked: Option<String>,
    /// The step before its message, where it is told already.
    has_reference: bool,
    has_worked: bool,
}

impl Written<'_> {
    /// Nobody heard its end.
    fn is_broken_off(&self) -> bool {
        self.said.is_some_and(|said| match &said.turn {
            Some(kept) => {
                let notice = kept.notice.as_ref();
                notice.is_some_and(|notice| notice.code == notice::TURN_INTERRUPTED)
            }
            None => true,
        })
    }

    /// Something was said in it then, by the clock of Linux: never before it began, nor after it
    /// ended, by this computer's.
    fn goes_on(&mut self, at: Timestamp) {
        let kept = self.said.and_then(|said| said.turn.as_ref());
        let ended_at = kept.map_or(Timestamp::MAX, |kept| kept.ended_at);
        self.at = at.min(ended_at).max(self.at);
    }
}

#[derive(Debug)]
struct Writer<'a> {
    servers: &'a [String],
    times: &'a AgyTimes,
    read: Read,
    turn: Option<Written<'a>>,
    ids: HashSet<String>,
    /// The time of the latest message anybody knows the time of.
    at: Timestamp,
    /// The step said before the one that may be an error.
    before_last: Option<u64>,
    /// The step or the call told last so far.
    after: Option<String>,
    changes: HashMap<String, Change>,
    draft: Draft,
    /// The message that is told next is one for plans.
    is_next_planned: bool,
}

impl<'a> Writer<'a> {
    fn new(servers: &'a [String], times: &'a AgyTimes, changes: HashMap<String, Change>) -> Self {
        Self {
            servers,
            times,
            read: Read::default(),
            turn: None,
            ids: HashSet::new(),
            at: Timestamp::UNIX_EPOCH,
            before_last: None,
            after: None,
            changes,
            draft: Draft::default(),
            is_next_planned: false,
        }
    }

    fn free_id(&mut self, id: &str) -> String {
        let mut free = id.to_owned();
        let mut count = 2;
        while !self.ids.insert(free.clone()) {
            free = format!("{id}-{count}");
            count += 1;
        }
        free
    }

    /// `at` names one that nobody kept anything of: what stands before it never changes.
    /// `sent_at` is when that one was sent. `is_followed`: something came of it.
    fn message(
        &mut self,
        said: Option<&'a AgySaid>,
        words: &str,
        at: usize,
        sent_at: Option<Timestamp>,
        is_followed: bool,
    ) {
        if let Some(said) = said.filter(|said| said.is_unheard) {
            self.read.unheard.insert(said.id.clone());
            return;
        }
        let id = said.map_or_else(|| format!("asked-{at}"), |said| said.id.clone());
        let id = self.free_id(&id);
        if let Some(said) = said {
            self.at = said.at;
            self.read.said.push(said.clone());
        }
        let (keys, images): (&[String], _) = match said {
            Some(said) => (&said.keys, said.images.clone()),
            None => (&[], Vec::new()),
        };
        let body = row_of_message(keys, words, images, false);
        let mut entry = Entry::new(item_of(&id, self.at, body));
        // The program was gone before the model read it: it stands behind that turn's end.
        let is_joined = said.is_some_and(|said| said.is_joined)
            && (is_followed || !self.turn.as_ref().is_some_and(Written::is_broken_off));
        if let Some(turn) = self.turn.as_mut().filter(|_| is_joined) {
            self.read.joined.insert(id);
            turn.rows.push(entry);
            turn.marked = None;
            return;
        }
        let is_first = self.turn.is_none() && self.read.turns.is_empty();
        self.close();
        if let Some(said) = said {
            // The turn before may have moved it.
            self.at = said.at;
        }
        let noted = sent_at.filter(|_| said.is_none()).map(|sent_at| {
            self.at = sent_at.max(self.at);
            entry.item.at = self.at;
            let mut new = AgySaid::new(&id, words, self.at, Vec::new());
            new.after.clone_from(&self.after);
            self.read.said.push(new);
            self.read.said.len() - 1
        });
        let before = if is_first {
            Some(BEGINNING.to_owned())
        } else {
            self.read.last_step.map(step_name)
        };
        refer(&mut entry, before);
        self.draft.begin(std::mem::take(&mut self.is_next_planned));
        self.plan_is_passed(&entry);
        self.read.last_step = None;
        self.before_last = None;
        self.turn = Some(Written {
            said,
            id,
            began_at: self.at,
            at: self.at,
            noted,
            has_reference: entry.reference.is_some(),
            rows: vec![entry],
            ..Written::default()
        });
    }

    /// The model did what follows by itself.
    fn unasked(&mut self, said: &'a AgySaid) {
        self.close();
        self.at = said.at;
        self.read.said.push(said.clone());
        self.turn = Some(Written {
            said: Some(said),
            id: self.free_id(&said.id),
            began_at: self.at,
            at: self.at,
            has_reference: true,
            ..Written::default()
        });
    }

    /// The turn that is being told; one of its own for what stands before any message.
    fn turn(&mut self) -> &mut Written<'a> {
        self.turn.get_or_insert_with(|| Written {
            id: "asked".to_owned(),
            began_at: self.at,
            at: self.at,
            has_reference: true,
            ..Written::default()
        })
    }

    fn said(&mut self, kind: BlockKind, step: Option<&str>, came: &str) {
        let words = came.trim_start();
        if words.is_empty() {
            return;
        }
        let name = match step {
            Some(step) => row_id(kind, step),
            None => format!("text-{}", self.ids.len()),
        };
        let id = self.free_id(&name);
        let number = step.and_then(step_number);
        let said_at = number.and_then(|number| self.times.of_step(number));
        let turn = self.turn();
        if let Some(said_at) = said_at {
            turn.goes_on(said_at);
        }
        let at = turn.at;
        if !turn.has_reference
            && !turn.has_worked
            && let Some(before) = number.and_then(|number| number.checked_sub(2))
            && let Some(message) = turn.rows.first_mut()
        {
            refer(message, Some(step_name(before)));
        }
        turn.has_reference = true;
        let (in_item, in_full) = kind.limits();
        let bounded = bound_text(words, in_item, in_full);
        let body = kind.body(bounded.text, bounded.total, Some(at));
        let mut entry = Entry::new(item_of(&id, at, body));
        entry.full = bounded.total.map(|_| words.to_owned());
        turn.rows.push(entry);
        let is_marked = kind == BlockKind::Text && is_marked(came);
        turn.marked = is_marked.then(|| words.to_owned());
        self.before_last = self.read.last_step;
        self.read.last_step = number.or(self.read.last_step);
    }

    fn call(&mut self, call: &Call) {
        let id = self.free_id(&call.id);
        if let Some(change) = self.changes.get(&call.id) {
            self.draft.note(change);
        }
        let turn = self.turn();
        let at = turn.at;
        turn.has_worked = true;
        turn.marked = None;
        if is_quiet(call) {
            return;
        }
        turn.calls.push((turn.rows.len(), call.clone()));
        // Its row is made once it is known how the turn went.
        let body = ItemBody::Unknown;
        turn.rows.push(Entry::new(item_of(&id, at, body)));
    }

    /// The turn is told whole: its calls as they were left, and its end.
    fn close(&mut self) {
        let Some(mut turn) = self.turn.take() else {
            return;
        };
        let began_at = turn.began_at;
        let kept = turn.said.and_then(|said| said.turn.clone());
        let is_done = kept
            .as_ref()
            .is_some_and(|kept| kept.reason == TurnEndReason::Done);
        let marked = turn.marked.take().filter(|_| !is_done);
        if marked.is_some() {
            turn.rows.pop();
            self.read.last_step = self.before_last;
        }
        let failure = marked.map(|marked| {
            let mut params = Failure::read(&marked).params(began_at);
            if began_at == Timestamp::UNIX_EPOCH {
                // Counted from then on, and nobody knows when that was.
                params.remove(notice::RESETS_AT);
            }
            AgyNotice {
                code: notice::TURN_ERROR.to_owned(),
                params,
            }
        });
        let (reason, told) = match (&kept, failure, turn.said) {
            (Some(kept), failure, _) => (kept.reason, kept.notice.clone().or(failure)),
            (None, Some(failure), _) => (TurnEndReason::Error, Some(failure)),
            // It was sent from here, and nobody heard it end: its program was gone before.
            (None, None, Some(_)) => {
                let interrupted = AgyNotice {
                    code: notice::TURN_INTERRUPTED.to_owned(),
                    params: BTreeMap::new(),
                };
                (TurnEndReason::Stopped, Some(interrupted))
            }
            (None, None, None) => (TurnEndReason::Unknown, None),
        };
        let left = match reason {
            TurnEndReason::Done | TurnEndReason::Unknown => Left::Behind,
            TurnEndReason::Error | TurnEndReason::Stopped => Left::Stopped,
        };
        let mut files: Vec<FileChange> = Vec::new();
        for (at, call) in &turn.calls {
            let entry = &mut turn.rows[*at];
            if sessions::is_start(call, self.servers) {
                entry.item.body = sessions::card(call, self.servers, left, began_at);
                continue;
            }
            let (mut shown, full) = row_of(call, &entry.item.id, self.servers, left);
            // When it ended nobody wrote down.
            shown.ended_at = None;
            if let Some(change) = change_of(&shown).filter(|_| !has_own_file(call)) {
                note_change(&mut files, change);
            }
            entry.item.body = ItemBody::Tool(Box::new(shown));
            entry.full = full;
        }
        let kept = kept.or_else(|| {
            let noted = self.read.said.get_mut(turn.noted?)?;
            self.at = turn.at;
            // Read again it ends as it did now.
            noted.turn = Some(AgyTurnKept {
                ended_at: turn.at,
                reason,
                tokens: None,
                notice: told.clone(),
            });
            noted.turn.clone()
        });
        let ended_at = kept.as_ref().map_or(turn.at, |kept| kept.ended_at);
        let came_to = self.draft.take();
        let is_through = matches!(reason, TurnEndReason::Done | TurnEndReason::Unknown);
        if let Some(words) = came_to.filter(|_| is_through) {
            let id = self.free_id(&plan::row_id(&turn.id));
            let (body, full) = plan::said(&words);
            let mut entry = Entry::new(item_of(&id, ended_at, body));
            entry.full = full;
            turn.rows.push(entry);
            self.read.open_plan = Some(id);
        }
        let (notice_id, end_id) = end_ids(&turn.id);
        if let Some(AgyNotice { code, params }) = told {
            let fallback = words_of(&code);
            let mut item = item_of(&notice_id, ended_at, ItemBody::Notice { code, params });
            item.fallback = fallback;
            turn.rows.push(Entry::new(item));
        }
        let end = ItemBody::TurnEnd {
            reason,
            files,
            duration_ms: kept
                .as_ref()
                .and_then(|_| u32::try_from(millis_between(began_at, ended_at)).ok()),
            tokens: kept.and_then(|kept| kept.tokens),
            cost_usd: None,
        };
        turn.rows.push(Entry::new(item_of(&end_id, ended_at, end)));
        self.read.turns.push(turn.rows);
    }

    /// The person's next message, `entry`, says what becomes of the plan before it.
    fn plan_is_passed(&mut self, entry: &Entry) {
        let Some(row) = self.read.open_plan.take() else {
            return;
        };
        if !plan::is_go_ahead(&entry.item.body) {
            return;
        }
        let mut rows = self.read.turns.iter_mut().rev().flatten();
        if let Some(asked) = rows.find(|one| one.item.id == row)
            && let Some(card) = plan::card_of(&asked.item.body, plan::approved(entry.item.at))
        {
            asked.item.body = card;
        }
    }

    fn finish(mut self) -> Read {
        self.close();
        self.read
    }
}

fn change_of(shown: &ToolCall) -> Option<FileChange> {
    let is_done = shown.state == ToolState::Done;
    is_done.then(|| shown.file_change.clone()).flatten()
}
