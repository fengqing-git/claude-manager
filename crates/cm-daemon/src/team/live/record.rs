//! Recording items as numbered events, and writing them out: to the transcript file first,
//! then to clients as one `team.jobEvents`. Pieces of plain output and of one streamed message
//! that wait together become one event.

use cm_proto::{
    Event, HostAgentKind, TeamDeliveryState, TeamInput, TeamJobEvent, TeamJobEvents, TeamJobItem,
    TeamJobState, TeamTokens,
};
use jiff::Timestamp;

use super::{Live, Log, bound, store};
use crate::team::Team;
use crate::team::board::Worker;

/// A run writes out once this much waits, rather than at its next tick.
const MAX_PENDING_BYTES: usize = 512 * 1024;
/// Lines of plain output that wait together become one event up to this size.
const MAX_MERGED_OUTPUT: usize = 16 * 1024;
/// Largest event written; a larger one is cut further.
const MAX_EVENT_BYTES: usize = 256 * 1024;
/// A batch larger than this is told without its events: clients that show the task read
/// them with `team.transcript`. Keeps the event bus small whatever a helper prints.
const MAX_TOLD_BYTES: usize = 32 * 1024;
/// Messages of one task whose delivery is followed; past it, states are recorded as told.
const MAX_FOLLOWED_MESSAGES: usize = 4096;

impl Team {
    /// Records what the helper did or said; written out at the next tick of its run, or at
    /// once by [`Team::flush_live`]. Says whether so much waits that it should be written now.
    pub(in crate::team) fn record(
        &self,
        id: &str,
        items: impl IntoIterator<Item = TeamJobItem>,
    ) -> bool {
        let items: Vec<TeamJobItem> = items.into_iter().collect();
        if items.is_empty() {
            return false;
        }
        {
            let mut board = self.board();
            let Some(entry) = board.get_mut(id) else {
                return false;
            };
            for item in &items {
                if let TeamJobItem::Finished {
                    input_tokens,
                    output_tokens,
                    ..
                } = item
                    && (input_tokens.is_some() || output_tokens.is_some())
                {
                    let used = entry.run_tokens.get_or_insert(TeamTokens {
                        input: 0,
                        output: 0,
                    });
                    used.input = used.input.saturating_add(input_tokens.unwrap_or(0));
                    used.output = used.output.saturating_add(output_tokens.unwrap_or(0));
                }
            }
        }
        let mut logs = self.live.logs();
        let log = logs.entry(id.to_owned()).or_insert_with(Log::new);
        for item in items {
            // A message still queued may say why it waits (held for the next run).
            if let TeamJobItem::Delivery { id, state, reason } = &item
                && !advances(log, id, *state)
                && !(*state == TeamDeliveryState::Queued
                    && reason.is_some()
                    && log.deliveries.get(id) == Some(&TeamDeliveryState::Queued))
            {
                continue;
            }
            push(log, item);
        }
        log.pending_bytes > MAX_PENDING_BYTES
    }

    /// Writes out what waits and tells clients.
    pub(in crate::team) async fn flush_live(&self, id: &str) {
        let Some(folder) = self.task_folder(id) else {
            return;
        };
        let _writing = self.live.writing.lock().await;
        self.write_pending(id, &folder).await;
    }

    /// The caller holds `writing`; `folder` is the task's ([`crate::team::report::task_folder`]).
    pub(super) async fn write_pending(&self, id: &str, folder: &std::path::Path) {
        let folder = folder.to_owned();
        let is_loaded = self.live.logs().get(id).is_some_and(|log| log.is_loaded);
        if !is_loaded {
            let (folder, job) = (folder.clone(), id.to_owned());
            let edges = tokio::task::spawn_blocking(move || store::edges(&folder, &job))
                .await
                .unwrap_or((None, None));
            load(&self.live, id, edges);
        }
        let events = {
            let mut logs = self.live.logs();
            let Some(log) = logs.get_mut(id) else {
                return;
            };
            log.pending_bytes = 0;
            std::mem::take(&mut log.pending)
        };
        let Some(last) = events.last().map(|event| event.seq) else {
            return;
        };
        let mut lines = Vec::new();
        for event in &events {
            lines.extend(line(event));
        }
        let told_bytes = lines.len();
        let (job, written) = (id.to_owned(), folder.clone());
        let appended = tokio::task::spawn_blocking(move || {
            let rotated = store::append(&written, &job, &lines)?;
            Ok::<_, std::io::Error>(rotated.then(|| store::edges(&written, &job).0).flatten())
        })
        .await;
        let first = match appended {
            Ok(Ok(first)) => first,
            Ok(Err(error)) => {
                tracing::warn!(job = id, error = %crate::errors::Chain(&error), "could not write a task transcript");
                None
            }
            Err(_) => None,
        };
        if let Some(log) = self.live.logs().get_mut(id) {
            log.written = log.written.max(last + 1);
            if let Some(first) = first {
                log.first = first;
            }
        }
        let input = self.input_of(id).await;
        let next = last + 1;
        let events = if told_bytes <= MAX_TOLD_BYTES {
            events
        } else {
            Vec::new()
        };
        self.events
            .publish(Event::TeamJobEvents(Box::new(TeamJobEvents {
                job: id.to_owned(),
                events,
                next,
                input,
            })));
    }

    /// How a message from the user reaches the task's helper now.
    pub(in crate::team) async fn input_of(&self, id: &str) -> TeamInput {
        let (worker, can_continue) = {
            let board = self.board();
            let Some(entry) = board.get(id) else {
                return TeamInput {
                    is_live: false,
                    can_continue: false,
                };
            };
            let worker = match entry.worker() {
                Worker::Account(_) => None,
                Worker::Agent(agent) => Some(agent.to_owned()),
            };
            let can_continue = entry.can_continue()
                && !entry.job.cleaned
                && entry.job.state != TeamJobState::Cancelled;
            (worker, can_continue)
        };
        let is_live = match worker {
            None => true,
            Some(agent) => self.agent_kind(&agent).await == Some(HostAgentKind::ClaudeCode),
        };
        TeamInput {
            is_live,
            can_continue,
        }
    }

    async fn agent_kind(&self, agent: &str) -> Option<HostAgentKind> {
        let agent = agent.to_owned();
        self.store
            .call(move |store| store.list_host_agents())
            .await
            .ok()?
            .into_iter()
            .find(|record| record.id == agent)
            .and_then(crate::team::agents::Agent::from_record)
            .map(|found| found.kind)
    }
}

/// Moves the log's numbers past what the file already holds, once.
fn load(live: &Live, id: &str, (first, last): (Option<u64>, Option<u64>)) {
    let mut logs = live.logs();
    let log = logs.entry(id.to_owned()).or_insert_with(Log::new);
    if log.is_loaded {
        return;
    }
    let offset = last.unwrap_or(0);
    for event in &mut log.pending {
        event.seq += offset;
    }
    log.next += offset;
    log.written += offset;
    log.first = first.unwrap_or(log.written);
    log.is_loaded = true;
}

/// Whether `state` takes the message further: queued, then sent, then delivered or failed, and
/// never back, whatever order the writer and the helper's acknowledgement are heard in.
fn advances(log: &mut Log, message: &str, state: TeamDeliveryState) -> bool {
    let rank = |state: TeamDeliveryState| match state {
        TeamDeliveryState::Queued => 0,
        TeamDeliveryState::Sent => 1,
        TeamDeliveryState::Delivered | TeamDeliveryState::Failed => 2,
    };
    match log.deliveries.get(message) {
        Some(reached) if rank(*reached) >= rank(state) => false,
        Some(_) => {
            log.deliveries.insert(message.to_owned(), state);
            true
        }
        None => {
            if log.deliveries.len() < MAX_FOLLOWED_MESSAGES {
                log.deliveries.insert(message.to_owned(), state);
            }
            true
        }
    }
}

fn push(log: &mut Log, item: TeamJobItem) {
    if let Some(last) = log.pending.last_mut() {
        match (&mut last.item, &item) {
            (
                TeamJobItem::Output { stream, text: kept },
                TeamJobItem::Output { stream: next, text },
            ) if stream == next && kept.len() + text.len() < MAX_MERGED_OUTPUT => {
                kept.push('\n');
                kept.push_str(text);
                log.pending_bytes += text.len() + 1;
                return;
            }
            (
                TeamJobItem::Text {
                    text: kept,
                    group: Some(group),
                    parent,
                },
                TeamJobItem::Text {
                    text,
                    group: Some(next),
                    parent: next_parent,
                },
            ) if group == next
                && parent == next_parent
                && kept.len() + text.len() < bound::MAX_TEXT =>
            {
                kept.push_str(text);
                log.pending_bytes += text.len();
                return;
            }
            _ => {}
        }
    }
    let event = TeamJobEvent {
        seq: log.next,
        at: Timestamp::now(),
        item,
    };
    log.next += 1;
    log.pending_bytes += serde_json::to_vec(&event).map_or(0, |bytes| bytes.len());
    log.pending.push(event);
}

/// The event as one line of the file, cut further when it is still too large.
fn line(event: &TeamJobEvent) -> Vec<u8> {
    let mut line = serde_json::to_vec(event).unwrap_or_default();
    if line.len() > MAX_EVENT_BYTES {
        let smaller = TeamJobEvent {
            seq: event.seq,
            at: event.at,
            item: shrunk(&event.item),
        };
        line = serde_json::to_vec(&smaller).unwrap_or_default();
    }
    line.push(b'\n');
    line
}

/// The item with every long string cut hard; a tool's input that is still large goes.
fn shrunk(item: &TeamJobItem) -> TeamJobItem {
    const LIMIT: usize = 8 * 1024;
    let mut item = item.clone();
    match &mut item {
        TeamJobItem::Tool { input, .. } => {
            let cut = cut_strings(input, 2 * 1024);
            *input =
                if serde_json::to_vec(&cut).map_or(0, |bytes| bytes.len()) > MAX_EVENT_BYTES / 2 {
                    serde_json::Value::Null
                } else {
                    cut
                };
        }
        TeamJobItem::Message { text, images, .. } => {
            *text = bound::cut(text, LIMIT);
            for image in images {
                image.thumbnail = None;
            }
        }
        TeamJobItem::Text { text, .. }
        | TeamJobItem::Thinking { text, .. }
        | TeamJobItem::Output { text, .. }
        | TeamJobItem::Notice { text, .. }
        | TeamJobItem::Finished { text, .. } => *text = bound::cut(text, LIMIT),
        TeamJobItem::ToolResult { output, .. } => *output = bound::cut(output, LIMIT),
        TeamJobItem::Todos { items } => items.truncate(20),
        TeamJobItem::Started { .. } | TeamJobItem::Delivery { .. } => {}
    }
    item
}

fn cut_strings(value: &serde_json::Value, limit: usize) -> serde_json::Value {
    use serde_json::Value;
    match value {
        Value::String(text) => Value::String(bound::cut(text, limit)),
        Value::Array(items) => Value::Array(
            items
                .iter()
                .take(50)
                .map(|item| cut_strings(item, limit))
                .collect(),
        ),
        Value::Object(fields) => Value::Object(
            fields
                .iter()
                .take(50)
                .map(|(key, field)| (key.clone(), cut_strings(field, limit)))
                .collect(),
        ),
        other => other.clone(),
    }
}
