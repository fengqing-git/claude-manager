//! Items as numbered events, and the lines they are written as. Pieces of plain output and of
//! one streamed message that wait together become one event.

use cm_proto::{TeamJobEvent, TeamJobItem};
use jiff::Timestamp;

use super::bound;

/// A run writes out once this much waits, rather than at its next tick.
pub(crate) const MAX_PENDING_BYTES: usize = 512 * 1024;
/// Lines of plain output that wait together become one event up to this size.
const MAX_MERGED_OUTPUT: usize = 16 * 1024;
/// Largest event written; a larger one is cut further.
const MAX_EVENT_BYTES: usize = 256 * 1024;
/// A batch larger than this is told without its events: clients that show the task read
/// them with `crew.transcript`. Keeps the event bus small whatever a helper prints.
pub(crate) const MAX_TOLD_BYTES: usize = 32 * 1024;

/// Adds `item` to the events not written yet; pieces of one message or of plain output that
/// wait together become one event.
pub(crate) fn append(
    pending: &mut Vec<TeamJobEvent>,
    next: &mut u64,
    pending_bytes: &mut usize,
    item: TeamJobItem,
) {
    if let Some(last) = pending.last_mut() {
        match (&mut last.item, &item) {
            (
                TeamJobItem::Output { stream, text: kept },
                TeamJobItem::Output { stream: next, text },
            ) if stream == next && kept.len() + text.len() < MAX_MERGED_OUTPUT => {
                kept.push('\n');
                kept.push_str(text);
                *pending_bytes += text.len() + 1;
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
                *pending_bytes += text.len();
                return;
            }
            _ => {}
        }
    }
    let event = TeamJobEvent {
        seq: *next,
        at: Timestamp::now(),
        item,
    };
    *next += 1;
    *pending_bytes += serde_json::to_vec(&event).map_or(0, |bytes| bytes.len());
    pending.push(event);
}

/// The event as one line of the file, cut further when it is still too large.
pub(crate) fn line(event: &TeamJobEvent) -> Vec<u8> {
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

#[cfg(test)]
mod tests {
    use cm_proto::TeamOutputStream;

    use super::*;

    fn output(text: &str) -> TeamJobItem {
        TeamJobItem::Output {
            stream: TeamOutputStream::Stdout,
            text: text.to_owned(),
        }
    }

    #[test]
    fn pieces_that_wait_together_become_one_event() {
        let (mut pending, mut next, mut bytes) = (Vec::new(), 1, 0);
        for item in [
            output("one"),
            output("two"),
            TeamJobItem::Output {
                stream: TeamOutputStream::Stderr,
                text: "three".into(),
            },
        ] {
            append(&mut pending, &mut next, &mut bytes, item);
        }
        assert_eq!((pending.len(), next), (2, 3));
        assert_eq!(pending[0].item, output("one\ntwo"));
        assert!(bytes > 0);
    }

    #[test]
    fn an_event_too_large_for_its_line_is_cut() {
        let event = TeamJobEvent {
            seq: 7,
            at: Timestamp::UNIX_EPOCH,
            item: output(&"x".repeat(MAX_EVENT_BYTES)),
        };
        let line = line(&event);
        assert!(line.len() < 16 * 1024 && line.ends_with(b"\n"));
        let read: TeamJobEvent = serde_json::from_slice(&line).unwrap();
        assert_eq!(read.seq, 7);
    }
}
