//! What an agent did and said on a task, as far as a phone is shown it: as of a chat, a tool's
//! one line and whether it went well, nothing it was given or gave back, and that the agent
//! thought, not what.

use cm_chat_proto::limits::{MAX_LINE_CHARS, cut_bytes, cut_chars};
use cm_proto::{TeamJobEvent, TeamJobEvents, TeamJobItem, TeamOutputStream, TeamTranscript};
use cm_remote::api as phone;
use cm_remote::api::limits::{CREW_EVENT_TEXT_BYTES, CREW_LINE_BYTES};

use super::text::Places;
use super::{View, name_of, words};
use crate::crew::{ASK_CALL, without_command};

const MAX_TODOS: usize = 50;
const MAX_ID_BYTES: usize = 128;

impl View {
    pub(crate) fn transcript(
        &self,
        transcript: &TeamTranscript,
        places: &Places,
    ) -> phone::CrewTranscript {
        let TeamTranscript {
            job,
            events,
            next,
            first: _,
            has_earlier,
            has_later,
            input: _,
        } = transcript;
        let (from, to) = span(events, *next);
        phone::CrewTranscript {
            task: job.clone(),
            events: events.iter().filter_map(|one| event(one, places)).collect(),
            from,
            to,
            next: *next,
            has_earlier: *has_earlier,
            has_later: *has_later,
        }
    }

    pub(crate) fn task_events(
        &self,
        events: &TeamJobEvents,
        places: &Places,
    ) -> phone::CrewTaskEvents {
        let TeamJobEvents {
            job,
            events,
            next,
            input: _,
        } = events;
        let (from, to) = span(events, *next);
        phone::CrewTaskEvents {
            task: job.clone(),
            events: events.iter().filter_map(|one| event(one, places)).collect(),
            from,
            to,
        }
    }
}

/// The numbers `events` cover; `next` alone when there are none.
fn span(events: &[TeamJobEvent], next: u64) -> (u64, u64) {
    match (events.first(), events.last()) {
        (Some(first), Some(last)) => (first.seq, last.seq + 1),
        _ => (next, next),
    }
}

fn event(event: &TeamJobEvent, places: &Places) -> Option<phone::CrewTranscriptEvent> {
    Some(phone::CrewTranscriptEvent {
        seq: event.seq,
        at: event.at,
        item: item(&event.item, places)?,
    })
}

fn id(id: &str) -> String {
    cut_bytes(id, MAX_ID_BYTES).to_owned()
}

fn item(item: &TeamJobItem, places: &Places) -> Option<phone::CrewTranscriptItem> {
    use phone::CrewTranscriptItem as Item;
    let text = |text: &str| places.text(text, CREW_EVENT_TEXT_BYTES);
    let program = |text: &str| places.program(text, CREW_EVENT_TEXT_BYTES);
    Some(match item {
        TeamJobItem::Started { model, session: _ } => Item::Started {
            model: model.as_deref().map(name_of),
        },
        TeamJobItem::Message {
            from,
            text: said,
            images,
            id: named,
            plugin: _,
        } => Item::Message {
            from: words::transcript_speaker(*from),
            // A decision on a command says here how it was decided, never the command.
            text: text(without_command(said).as_deref().unwrap_or(said)),
            images: u32::try_from(images.len()).unwrap_or(u32::MAX),
            id: named.as_deref().map(id),
        },
        TeamJobItem::Delivery {
            id: named,
            state,
            reason,
        } => Item::Delivery {
            id: id(named),
            state: words::delivery_state(*state),
            reason: reason
                .as_deref()
                .map(|reason| places.plain(reason, CREW_LINE_BYTES)),
        },
        TeamJobItem::Text {
            text: said,
            group,
            parent,
        } => Item::Text {
            text: text(said),
            group: group.as_deref().map(id),
            parent: parent.as_deref().map(id),
        },
        TeamJobItem::Thinking { text: _, parent } => Item::Thinking {
            parent: parent.as_deref().map(id),
        },
        TeamJobItem::Tool {
            id: named,
            name,
            input,
            parent,
        } => Item::Tool {
            id: id(named),
            name: name_of(name),
            category: cm_chat::translate::tool_category(name),
            // What a member asks to run is its line's target: not for a phone either.
            target: target(input, places).filter(|_| name != ASK_CALL),
            parent: parent.as_deref().map(id),
        },
        TeamJobItem::ToolResult {
            id: named,
            output: _,
            is_error,
            images: _,
        } => Item::ToolResult {
            id: id(named),
            is_error: *is_error,
        },
        TeamJobItem::Todos { items } => Item::Todos {
            items: items
                .iter()
                .take(MAX_TODOS)
                .map(|todo| phone::CrewTodo {
                    content: places.line(&todo.content, CREW_LINE_BYTES),
                    status: words::todo(todo.status),
                    active_form: todo
                        .active_form
                        .as_deref()
                        .map(|form| places.line(form, CREW_LINE_BYTES)),
                })
                .collect(),
        },
        TeamJobItem::Output { stream, text: said } => Item::Output {
            stream: words::output_stream(*stream),
            // The words of a plain program, or what went wrong with any.
            text: match stream {
                TeamOutputStream::Stdout => text(said),
                TeamOutputStream::Stderr => program(said),
            },
        },
        TeamJobItem::Notice {
            text: said,
            is_error,
        } => Item::Notice {
            text: phone::CrewText {
                text: places.plain(said, CREW_LINE_BYTES),
                total: None,
            },
            is_error: *is_error,
        },
        TeamJobItem::Finished {
            is_error,
            text: said,
            duration_ms,
            input_tokens,
            output_tokens,
        } => Item::Finished {
            is_error: *is_error,
            // Its last words, or else the provider's.
            text: if *is_error { program(said) } else { text(said) },
            duration_ms: *duration_ms,
            input_tokens: *input_tokens,
            output_tokens: *output_tokens,
        },
    })
}

/// What a call acts on, in one line: as a chat says it.
fn target(input: &serde_json::Value, places: &Places) -> Option<String> {
    let target = cm_chat::translate::tool_target(input)?;
    let line = places.words(&target.short);
    let line = cut_chars(
        line.lines().next().unwrap_or_default().trim(),
        MAX_LINE_CHARS,
    );
    (!line.is_empty()).then(|| line.to_owned())
}

#[cfg(test)]
mod tests {
    use pretty_assertions::assert_eq;
    use serde_json::json;

    use super::*;

    fn shown(item: &TeamJobItem) -> phone::CrewTranscriptItem {
        let places = Places::home(std::path::Path::new("/Users/me"))
            .and_worktree(Some("/Users/me/app/.claude/worktrees/cm-x-t1"));
        super::item(item, &places).unwrap()
    }

    #[test]
    fn a_tool_says_its_line_and_no_more() {
        let call = shown(&TeamJobItem::Tool {
            id: "c1".into(),
            name: "Bash".into(),
            input: json!({"command": "cat /Users/me/app/.claude/worktrees/cm-x-t1/secret.txt"}),
            parent: None,
        });
        let phone::CrewTranscriptItem::Tool { target, .. } = &call else {
            panic!("{call:?}");
        };
        assert_eq!(target.as_deref(), Some("cat secret.txt"));
        let result = shown(&TeamJobItem::ToolResult {
            id: "c1".into(),
            output: "TOP SECRET".into(),
            is_error: true,
            images: 2,
        });
        assert_eq!(
            result,
            phone::CrewTranscriptItem::ToolResult {
                id: "c1".into(),
                is_error: true
            }
        );
        let thought = shown(&TeamJobItem::Thinking {
            text: "hidden".into(),
            parent: None,
        });
        assert!(!serde_json::to_string(&thought).unwrap().contains("hidden"));
    }

    #[test]
    fn a_decision_on_a_command_says_nothing_of_the_command() {
        let command = "git push origin HEAD";
        let said = format!(
            "[Claude Manager approval] The person approved the command you asked about. Run it \
             once:\n{command}"
        );
        let decided = shown(&TeamJobItem::Message {
            from: cm_proto::TeamSpeaker::User,
            text: said,
            images: Vec::new(),
            id: Some("s1".into()),
            plugin: None,
        });
        let asked = shown(&TeamJobItem::Tool {
            id: "c2".into(),
            name: ASK_CALL.into(),
            input: json!({"question": "May I?", "command": command}),
            parent: None,
        });
        let all = serde_json::to_string(&(decided, asked)).unwrap();
        assert!(!all.contains("git push"), "{all}");
        assert!(
            all.contains("The person approved the command you asked about."),
            "{all}"
        );
    }

    #[test]
    fn long_output_is_cut_and_says_so() {
        let long = "漢".repeat(CREW_EVENT_TEXT_BYTES);
        let output = shown(&TeamJobItem::Output {
            stream: TeamOutputStream::Stdout,
            text: long.clone(),
        });
        let phone::CrewTranscriptItem::Output { text, .. } = output else {
            panic!();
        };
        assert!(text.text.len() <= CREW_EVENT_TEXT_BYTES);
        assert_eq!(text.total, Some(u32::try_from(long.len()).unwrap()));
    }

    #[test]
    fn what_a_program_said_went_wrong_names_no_place() {
        let said = "cannot read /opt/PLACE/auth.json of zoe@example.com".to_owned();
        for item in [
            TeamJobItem::Output {
                stream: TeamOutputStream::Stderr,
                text: said.clone(),
            },
            TeamJobItem::Finished {
                is_error: true,
                text: said.clone(),
                duration_ms: None,
                input_tokens: None,
                output_tokens: None,
            },
        ] {
            let shown = serde_json::to_string(&shown(&item)).unwrap();
            assert!(shown.contains("…/auth.json of z•••@example.com"), "{shown}");
        }
        let words = shown(&TeamJobItem::Finished {
            is_error: false,
            text: "See /opt/PLACE/a.".into(),
            duration_ms: None,
            input_tokens: None,
            output_tokens: None,
        });
        let phone::CrewTranscriptItem::Finished { text, .. } = words else {
            panic!();
        };
        assert_eq!(text.text, "See /opt/PLACE/a.", "the agent's own words");
    }

    #[test]
    fn the_numbers_a_page_covers_count_what_is_not_shown() {
        let at = "2026-11-17T10:00:00Z".parse().unwrap();
        let one = |seq| TeamJobEvent {
            seq,
            at,
            item: TeamJobItem::Started {
                model: None,
                session: Some("s".into()),
            },
        };
        assert_eq!(span(&[one(3), one(4), one(9)], 12), (3, 10));
        assert_eq!(span(&[], 12), (12, 12));
    }
}
