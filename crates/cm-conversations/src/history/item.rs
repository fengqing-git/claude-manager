//! A shown record as the contract's items. Ids stay the same while the file only grows, and
//! the ones a live conversation also knows match it: a person's message is named by its
//! record's uuid (what rewinding and forking name), a call by the CLI's id for it. Other items,
//! and those whose uuid or call id is not the first of its kind or not plain, are named by
//! where their record starts. `order` is that place too, so items sort as the file has them.

use cm_chat_proto::limits::{
    self, MAX_ASSISTANT_BYTES, MAX_ASSISTANT_ITEM_BYTES, MAX_THINKING_BYTES,
    MAX_THINKING_ITEM_BYTES, MAX_USER_ITEM_BYTES,
};
use cm_chat_proto::{ChatItem, ItemBody, notice};
use jiff::Timestamp;
use serde_json::Value;

use super::error::HistoryError;
use super::image::{MAX_IMAGE_INDEX, chat_image};
use super::index::Index;
use super::lines::Bytes;
use super::record::{self, AGENT_TOOLS, Draft, MAX_NAME_CHARS, Notification, drafts, notification};
use super::strings::{clean, is_plain_name};
use super::tool::{self, Joined};
use super::{MAX_FULL_OUTPUT_CHARS, MAX_RECORD_ITEMS, MAX_TEXT_CHARS, MAX_THINKING_CHARS};

/// Items of a record per place in `order`.
const ORDER_STEP: u64 = 1024;

/// One item of a record, with what a page needs to know of it.
#[derive(Debug, Clone)]
pub(crate) struct Built {
    pub(crate) item: ChatItem,
    /// Where its record starts.
    pub(crate) offset: u64,
    pub(crate) position: u16,
    /// The call, when runs of calls in a row take it in.
    pub(crate) run_call: Option<String>,
    /// A call that may have started a subagent.
    pub(crate) is_agent: bool,
    /// The whole text, when asked for and the item holds only part of it.
    pub(crate) full: Option<String>,
}

/// Reads records of one transcript for their items.
pub(crate) struct Reader<'a> {
    pub(crate) index: &'a Index,
    pub(crate) file: &'a mut dyn Bytes,
    /// For records before any that said when it was written.
    pub(crate) fallback_at: Timestamp,
    /// Bytes of records read so far.
    pub(crate) read: u64,
}

impl Reader<'_> {
    pub(crate) fn record(&mut self, at: u32) -> Result<Value, HistoryError> {
        let record = self.index.record(self.file, at)?;
        let len = self
            .index
            .entries
            .get(at as usize)
            .map_or(0, |entry| entry.len);
        self.read += u64::from(len);
        Ok(record)
    }

    /// Every item entry `at` shows, in order.
    pub(crate) fn items(&mut self, at: u32, keep_full: bool) -> Result<Vec<Built>, HistoryError> {
        let entry = *self
            .index
            .entries
            .get(at as usize)
            .ok_or(HistoryError::Changed)?;
        let record = self.record(at)?;
        let uuid = record.get("uuid").and_then(Value::as_str);
        let base = uuid.filter(|uuid| {
            is_plain_name(uuid, MAX_NAME_CHARS) && self.index.first_with_uuid(uuid) == Some(at)
        });
        let when = Timestamp::from_millisecond(entry.at).unwrap_or(self.fallback_at);
        let drafts = drafts_of(self.index, &record, at);
        if drafts.len() != usize::from(entry.items) {
            return Err(HistoryError::Changed);
        }
        let mut built = Vec::with_capacity(drafts.len());
        for (position, draft) in drafts.into_iter().enumerate() {
            let place = Some(position);
            let run_call = match &draft {
                Draft::Tool { call, .. } if draft.is_call() => Some(call.clone()),
                _ => None,
            };
            let is_agent = matches!(&draft, Draft::Tool { name, .. } if AGENT_TOOLS.contains(name));
            let (id, joined) = match draft {
                Draft::User { text, images } => {
                    let full = clean(&text, MAX_TEXT_CHARS);
                    let bounded = limits::bound_text(&full, MAX_USER_ITEM_BYTES, usize::MAX);
                    let images = images
                        .into_iter()
                        .take(MAX_IMAGE_INDEX)
                        .enumerate()
                        .map(|(number, block)| {
                            chat_image(block, id('i', base, entry.offset, Some(number)))
                        })
                        .collect();
                    let total = bounded.total;
                    let is_report = cm_chat_proto::is_report_text(&bounded.text);
                    // What was put in among Claude's work opens no turn to go back to.
                    let is_prompt = record::kind(&record) == Some("user");
                    let body = ItemBody::User {
                        text: bounded.text,
                        text_total: total,
                        images,
                        from_queue: false,
                        is_automatic: false,
                        is_report,
                        reference: base.filter(|_| is_prompt).map(str::to_owned), // chat:
                    };
                    let full = total.map(|_| full);
                    (id('u', base, entry.offset, None), Joined { body, full })
                }
                Draft::Stopped => {
                    let body = ItemBody::Notice {
                        code: notice::TURN_STOPPED.to_owned(),
                        params: Default::default(),
                    };
                    (
                        id('s', base, entry.offset, None),
                        Joined { body, full: None },
                    )
                }
                Draft::Text(text) => {
                    let full = clean(text, MAX_TEXT_CHARS);
                    let bounded =
                        limits::bound_text(&full, MAX_ASSISTANT_ITEM_BYTES, MAX_ASSISTANT_BYTES);
                    let full = bounded
                        .total
                        .map(|_| limits::cut_bytes(&full, MAX_ASSISTANT_BYTES).to_owned());
                    let body = ItemBody::Assistant {
                        text: bounded.text,
                        text_total: bounded.total,
                        is_streaming: false,
                    };
                    (id('a', base, entry.offset, place), Joined { body, full })
                }
                Draft::Thinking(text) => {
                    let full = clean(text, MAX_THINKING_CHARS);
                    let bounded =
                        limits::bound_text(&full, MAX_THINKING_ITEM_BYTES, MAX_THINKING_BYTES);
                    let full = bounded
                        .total
                        .map(|_| limits::cut_bytes(&full, MAX_THINKING_BYTES).to_owned());
                    let body = ItemBody::Thinking {
                        text: bounded.text,
                        text_total: bounded.total,
                        is_streaming: false,
                        ended_at: None, // chat:
                    };
                    (id('t', base, entry.offset, place), Joined { body, full })
                }
                Draft::Tool { call, name, input } => {
                    let is_first = is_plain_name(&call, MAX_NAME_CHARS)
                        && self.index.first_call(&call)
                            == Some((at, u16::try_from(position).unwrap_or(u16::MAX)));
                    let id = if is_first {
                        format!("c-{call}")
                    } else {
                        id('c', None, entry.offset, place)
                    };
                    (id, tool::call_body(self, &call, name, input)?)
                }
                Draft::TaskEnded(word) => {
                    let call = self
                        .index
                        .starter_of(&word)
                        .ok_or(HistoryError::Changed)?
                        .to_owned();
                    let id = if is_plain_name(&call, MAX_NAME_CHARS) {
                        format!("r-{call}")
                    } else {
                        id('r', None, entry.offset, None)
                    };
                    let body = tool::task_body(self, call, word)?;
                    (id, Joined { body, full: None })
                }
            };
            built.push(Built {
                item: ChatItem {
                    id,
                    order: entry
                        .offset
                        .saturating_mul(ORDER_STEP)
                        .saturating_add(position as u64),
                    at: when,
                    fallback: None,
                    body: joined.body,
                },
                offset: entry.offset,
                position: u16::try_from(position).unwrap_or(u16::MAX),
                run_call,
                is_agent,
                full: joined.full.filter(|_| keep_full),
            });
        }
        Ok(built)
    }

    /// The call's last result: whether it failed, and what it gave back.
    pub(crate) fn result_of(&mut self, call: &str) -> Result<Option<(bool, String)>, HistoryError> {
        let Some((at, block)) = self.index.result_of(call) else {
            return Ok(None);
        };
        let record = self.record(at)?;
        let block = usize::from(block);
        let is_this = record::tool_results(&record)
            .iter()
            .any(|(found, said)| *found == block && said == call);
        Ok(is_this
            .then(|| record::tool_result(&record, block, MAX_FULL_OUTPUT_CHARS))
            .flatten())
    }

    /// The last word of the background task the call started.
    pub(crate) fn last_word_of(
        &mut self,
        call: &str,
    ) -> Result<Option<Notification>, HistoryError> {
        let Some(at) = self.index.last_word_of(call) else {
            return Ok(None);
        };
        let record = self.record(at)?;
        Ok(notification(&record).filter(|word| self.index.starter_of(word) == Some(call)))
    }

    /// The subagent the call's result names.
    pub(crate) fn agent_of(&mut self, call: &str) -> Result<Option<String>, HistoryError> {
        let Some(at) = self.index.agent_of(call) else {
            return Ok(None);
        };
        let record = self.record(at)?;
        let is_this = record::tool_results(&record)
            .iter()
            .any(|(_, said)| said == call);
        Ok(is_this
            .then(|| record::started_agent(&record).map(str::to_owned))
            .flatten())
    }

    /// What the first call with this id acts on, in one line, and the whole command it gave.
    pub(crate) fn given_to(
        &mut self,
        call: &str,
    ) -> Result<(Option<String>, Option<String>), HistoryError> {
        let Some((at, position)) = self.index.first_call(call) else {
            return Ok((None, None));
        };
        let record = self.record(at)?;
        let found = drafts(&record).into_iter().nth(usize::from(position));
        let Some(Draft::Tool { input, .. }) = found else {
            return Ok((None, None));
        };
        let command = input.and_then(|input| input.get("command")?.as_str());
        Ok((tool::target(input), command.map(str::to_owned)))
    }

    /// The call shown at `position` of entry `at`, for the group of a run that starts there.
    pub(crate) fn call_at(
        &mut self,
        at: u32,
        position: u16,
    ) -> Result<Option<String>, HistoryError> {
        let record = self.record(at)?;
        let found = drafts_of(self.index, &record, at)
            .into_iter()
            .nth(usize::from(position));
        Ok(match found {
            Some(Draft::Tool { call, .. }) => Some(call),
            _ => None,
        })
    }
}

/// The record's drafts as entry `at` counts them: within the limit, and a background task's
/// word only where it is that task's last and says how it ended.
pub(crate) fn drafts_of<'r>(index: &Index, record: &'r Value, at: u32) -> Vec<Draft<'r>> {
    let mut found = drafts(record);
    found.truncate(MAX_RECORD_ITEMS);
    found.retain(|draft| {
        draft.has_row()
            && match draft {
                Draft::TaskEnded(word) => index
                    .starter_of(word)
                    .is_some_and(|call| index.last_word_of(call) == Some(at)),
                _ => true,
            }
    });
    found
}

fn id(kind: char, base: Option<&str>, offset: u64, position: Option<usize>) -> String {
    match (base, position) {
        (Some(uuid), None) => format!("{kind}-{uuid}"),
        (Some(uuid), Some(position)) => format!("{kind}-{uuid}-{position}"),
        (None, None) => format!("{kind}@{offset}"),
        (None, Some(position)) => format!("{kind}@{offset}-{position}"),
    }
}

/// The entry an item or image id names; whether it really is that item is the caller's to
/// see by building the entry's items.
pub(crate) fn entry_of(index: &Index, id: &str) -> Option<u32> {
    let mut characters = id.chars();
    let kind = characters.next()?;
    let rest = characters.as_str();
    if let Some(place) = rest.strip_prefix('@') {
        let offset = place.split('-').next()?.parse::<u64>().ok()?;
        return index.entry_at(offset);
    }
    let name = rest.strip_prefix('-')?;
    match kind {
        'u' | 's' => index.first_with_uuid(name),
        'a' | 't' | 'i' => index.first_with_uuid(name.rsplit_once('-')?.0),
        'c' => index.first_call(name).map(|(at, _)| at),
        'r' => index.last_word_of(name),
        _ => None,
    }
}
