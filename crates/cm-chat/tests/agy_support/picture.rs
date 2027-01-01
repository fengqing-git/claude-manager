//! What a viewer sees, in words: one line for each thing in the conversation, then how it stands.

use cm_chat_proto::{CardAnswer, CardAsk, CardState, ChatItem, ItemBody, PlanDecision};

use super::Viewer;

fn word(value: &impl serde::Serialize) -> String {
    let value = serde_json::to_value(value).expect("a value");
    value
        .as_str()
        .map_or_else(|| value.to_string(), str::to_owned)
}

pub fn line_of(item: &ChatItem) -> String {
    match &item.body {
        ItemBody::User {
            text,
            images,
            is_automatic,
            ..
        } => {
            let images = "[image]".repeat(images.len());
            let by = if *is_automatic { "app" } else { "" };
            format!("{by}> {text}{images}")
        }
        ItemBody::Assistant { text, .. } => format!("said {text}"),
        ItemBody::Thinking { text, .. } => format!("thought {text}"),
        ItemBody::Tool(tool) => {
            let target = tool.target.as_deref().unwrap_or_default();
            let output = tool.output.as_deref().unwrap_or_default().trim_end();
            let output: String = output.replace('\n', " / ").chars().take(60).collect();
            let refused = if tool.is_refused { " refused" } else { "" };
            let state = word(&tool.state);
            format!("{} {target}: {state}{refused} {output}", tool.name)
                .trim_end()
                .to_owned()
        }
        ItemBody::Card(card) if matches!(card.ask, CardAsk::PlanReview { .. }) => {
            let CardAsk::PlanReview { plan, .. } = &card.ask else {
                unreachable!("it is one")
            };
            let state = match &card.state {
                CardState::Answered {
                    answer:
                        CardAnswer::Plan {
                            decision: PlanDecision::Approve { then },
                        },
                    ..
                } => format!("approve {}", word(then)),
                other => word(&serde_json::to_value(other).expect("a state")["state"]),
            };
            format!("plan {state} {plan}")
        }
        ItemBody::Card(card) => {
            let state = match &card.state {
                CardState::Answered {
                    answer: CardAnswer::Permission { decision, .. },
                    ..
                } => word(decision),
                CardState::Answered {
                    answer:
                        CardAnswer::Question {
                            answers,
                            is_skipped,
                        },
                    ..
                } => {
                    let said = answers.iter().map(|answer| {
                        let own = answer.other.iter().map(|words| format!("\"{words}\""));
                        let picked = answer.labels.iter().cloned().chain(own);
                        picked.collect::<Vec<_>>().join("+")
                    });
                    let said = said.collect::<Vec<_>>().join(", ");
                    if *is_skipped {
                        "skipped".to_owned()
                    } else {
                        format!("answered {said}")
                    }
                }
                other => word(&serde_json::to_value(other).expect("a state")["state"]),
            };
            format!("card {state}")
        }
        ItemBody::Notice { code, params } => {
            let mut line = format!("notice {code}");
            for (name, value) in params {
                line.push_str(&format!(" {name}={value}"));
            }
            line
        }
        ItemBody::TurnEnd {
            reason,
            tokens,
            files,
            ..
        } => {
            let tokens = tokens.map_or(0, |tokens| tokens.output);
            let files = files.iter().map(|file| format!(" {}", file.path));
            format!("end {} {tokens}{}", word(reason), files.collect::<String>())
        }
        other => word(other),
    }
}

pub fn picture_of(viewer: &Viewer) -> Vec<String> {
    let mut lines: Vec<String> = viewer.ordered().into_iter().map(line_of).collect();
    for entry in &viewer.queue {
        let stage = entry.stage.as_ref();
        let stage = stage.map_or_else(String::new, |stage| format!(" {}", word(stage)));
        let failed = if entry.is_failed { " failed" } else { "" };
        lines.push(format!("queued {}{stage}{failed}", entry.text));
    }
    let status = viewer.status.as_ref().expect("a status");
    lines.push(format!("-- {}", word(&status.state)));
    lines
}
