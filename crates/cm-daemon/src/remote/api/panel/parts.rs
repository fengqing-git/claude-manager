//! What changed between the panel a phone holds and the panel now, as `chat.watchPanel`'s parts,
//! each whole; and as many of them as one event holds.

use cm_chat_proto::ChatRef;
use cm_chat_proto::limits::encoded_len;
use cm_remote::api::limits::PANEL_EVENT_BYTES;
use cm_remote::api::{ChatPanel, PanelChanges, PanelPart};

/// The parts of `now` that differ from `held`, in the panel's order.
pub(super) fn changed(held: &ChatPanel, now: &ChatPanel) -> Vec<PanelPart> {
    let mut parts = Vec::new();
    if held.plan != now.plan {
        parts.push(PanelPart::Plan {
            plan: now.plan.clone(),
        });
    }
    if held.usage != now.usage {
        parts.push(PanelPart::Usage {
            usage: now.usage.clone(),
        });
    }
    if held.context != now.context {
        parts.push(PanelPart::Context {
            context: now.context.clone(),
        });
    }
    if held.mcp_servers != now.mcp_servers {
        parts.push(PanelPart::Mcp {
            servers: now.mcp_servers.clone(),
        });
    }
    if held.commands != now.commands {
        parts.push(PanelPart::Commands {
            commands: now.commands.clone(),
        });
    }
    if held.suggestion != now.suggestion {
        parts.push(PanelPart::Suggestion {
            suggestion: now.suggestion.clone(),
        });
    }
    if held.announcements != now.announcements {
        parts.push(PanelPart::Announcements {
            announcements: now.announcements.clone(),
        });
    }
    if held.tasks != now.tasks {
        parts.push(PanelPart::Tasks {
            tasks: now.tasks.clone(),
        });
    }
    if held.modes != now.modes {
        parts.push(PanelPart::Modes {
            modes: now.modes.clone(),
        });
    }
    if held.ultracode != now.ultracode {
        parts.push(PanelPart::Ultracode {
            ultracode: now.ultracode.clone(),
        });
    }
    if held.engine != now.engine {
        parts.push(PanelPart::Engine { engine: now.engine });
    }
    if held.cards != now.cards {
        parts.push(PanelPart::Cards {
            cards: now.cards.clone(),
        });
    }
    if held.outcomes != now.outcomes {
        parts.push(PanelPart::Outcomes {
            outcomes: now.outcomes.clone(),
        });
    }
    if (held.stream_chars, held.is_clearing) != (now.stream_chars, now.is_clearing) {
        parts.push(PanelPart::Activity {
            stream_chars: now.stream_chars,
            is_clearing: now.is_clearing,
        });
    }
    parts
}

/// One event's worth of `parts`, in order, within [`PANEL_EVENT_BYTES`], and whether any was
/// left for the next; `reload` alone when one of them would fit no event.
pub(super) fn one_event(chat: &ChatRef, parts: Vec<PanelPart>) -> (Vec<PanelPart>, bool) {
    let mut event = PanelChanges {
        chat: chat.clone(),
        revision: u64::MAX,
        parts: Vec::new(),
    };
    let fits = |event: &PanelChanges| encoded_len(event).is_ok_and(|len| len <= PANEL_EVENT_BYTES);
    let mut left = Vec::new();
    for part in parts {
        event.parts.push(part);
        if !fits(&event) {
            left.extend(event.parts.pop());
        }
    }
    for part in left.iter().cloned() {
        let alone = PanelChanges {
            parts: vec![part],
            ..event.clone()
        };
        if !fits(&alone) {
            return (vec![PanelPart::Reload], false);
        }
    }
    (event.parts, !left.is_empty())
}

#[cfg(test)]
mod tests {
    use cm_remote::api::{PanelPlanItem, PanelPlanStatus};

    use super::*;
    use crate::remote::testing::chats::chat;

    fn step(content: &str) -> PanelPlanItem {
        PanelPlanItem {
            content: content.to_owned(),
            status: PanelPlanStatus::Pending,
        }
    }

    #[test]
    fn says_only_the_parts_that_changed_each_whole() {
        let held = ChatPanel::empty(chat());
        assert!(changed(&held, &held).is_empty());
        let mut now = held.clone();
        now.plan = vec![step("one"), step("two")];
        now.stream_chars = 40;
        let parts = changed(&held, &now);
        assert_eq!(
            parts,
            vec![
                PanelPart::Plan {
                    plan: now.plan.clone()
                },
                PanelPart::Activity {
                    stream_chars: 40,
                    is_clearing: false
                },
            ]
        );
        let mut applied = held.clone();
        assert!(applied.apply(PanelChanges {
            chat: chat(),
            revision: 1,
            parts,
        }));
        applied.revision = 0;
        assert_eq!(applied, now);
    }

    fn small_part() -> PanelPart {
        PanelPart::Activity {
            stream_chars: 1,
            is_clearing: false,
        }
    }

    #[test]
    fn one_event_holds_what_fits_and_leaves_the_rest_for_the_next() {
        let big = PanelPart::Suggestion {
            suggestion: Some("s".repeat(PANEL_EVENT_BYTES * 2 / 3)),
        };
        let small = PanelPart::Activity {
            stream_chars: 1,
            is_clearing: false,
        };
        let (sent, is_left) = one_event(&chat(), vec![big.clone(), big.clone(), small.clone()]);
        assert_eq!(sent, vec![big.clone(), small]);
        assert!(is_left);
        let huge = PanelPart::Suggestion {
            suggestion: Some("s".repeat(PANEL_EVENT_BYTES)),
        };
        for parts in [vec![huge.clone()], vec![small_part(), huge]] {
            assert_eq!(one_event(&chat(), parts), (vec![PanelPart::Reload], false));
        }
        assert_eq!(one_event(&chat(), Vec::new()), (Vec::new(), false));
    }
}
