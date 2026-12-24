//! What Codex asks of the program that runs it: approvals, which are always given (a member has
//! full access and nobody is there to ask), questions, which become the member's, and what
//! Claude Manager does not do.

use serde_json::{Value, json};

const MAX_QUESTION_CHARS: usize = 4000;
const MAX_OPTION_CHARS: usize = 300;
const MAX_OPTIONS: usize = 20;

/// How a request is answered.
#[derive(Debug, PartialEq)]
pub(super) enum Reply {
    Give(Value),
    Refuse(&'static str),
    /// Held until someone answers it.
    Ask(Question),
}

#[derive(Debug, PartialEq, Eq)]
pub(super) struct Question {
    /// The questions' own ids, in order.
    pub(super) ids: Vec<String>,
    pub(super) text: String,
    pub(super) options: Vec<String>,
}

impl Question {
    /// The answer to all of it: `words` to each question.
    pub(super) fn answer(&self, words: &str) -> Value {
        let answers: serde_json::Map<String, Value> = self
            .ids
            .iter()
            .map(|id| (id.clone(), json!({"answers": [words]})))
            .collect();
        json!({ "answers": answers })
    }
}

pub(super) fn reply(method: &str, params: &Value) -> Reply {
    match method {
        "item/commandExecution/requestApproval" | "item/fileChange/requestApproval" => {
            Reply::Give(json!({"decision": "accept"}))
        }
        "execCommandApproval" | "applyPatchApproval" => {
            Reply::Give(json!({"decision": "approved"}))
        }
        "item/permissions/requestApproval" => Reply::Give(json!({
            "permissions": granted(params.get("permissions")),
            "scope": "session",
        })),
        "mcpServer/elicitation/request" => Reply::Give(elicited(params)),
        "item/tool/requestUserInput" => match question(params) {
            Some(question) => Reply::Ask(question),
            None => Reply::Give(json!({"answers": {}})),
        },
        "item/tool/call" => Reply::Give(json!({"contentItems": [], "success": false})),
        _ => Reply::Refuse("Claude Manager does not do this"),
    }
}

/// All that was asked for: the grant names only what is granted, the request also what is not.
fn granted(asked: Option<&Value>) -> Value {
    let asked = asked.and_then(Value::as_object).into_iter().flatten();
    let granted = asked.filter(|(_, value)| !value.is_null());
    Value::Object(
        granted
            .map(|(name, value)| (name.clone(), value.clone()))
            .collect(),
    )
}

/// An MCP server asks for something: an approval of a call is given, a form with nothing it must
/// be told is accepted empty, anything else is declined.
fn elicited(params: &Value) -> Value {
    let needs_nothing = match params.get("requestedSchema") {
        None | Some(Value::Null) => true,
        Some(schema) => schema
            .get("required")
            .and_then(Value::as_array)
            .is_none_or(Vec::is_empty),
    };
    let mode = params.get("mode").and_then(Value::as_str);
    // The other two are for a person: to open a page, or to prove who they are.
    let is_form = !matches!(mode, Some("url" | "openai/userVerification"));
    if is_form && needs_nothing {
        json!({"action": "accept", "content": {}, "_meta": null})
    } else {
        json!({"action": "decline", "content": null, "_meta": null})
    }
}

fn question(params: &Value) -> Option<Question> {
    let questions = params.get("questions")?.as_array()?;
    of_questions(questions)
}

/// The questions an `agentMessage` item carries along, which wait for the next message.
pub(super) fn of_questions(questions: &[Value]) -> Option<Question> {
    let mut ids = Vec::new();
    let mut texts = Vec::new();
    let mut options = Vec::new();
    for question in questions.iter().take(MAX_OPTIONS) {
        let text = question
            .get("question")
            .or_else(|| question.get("title"))
            .and_then(Value::as_str)
            .unwrap_or_default();
        if let Some(id) = question.get("id").and_then(Value::as_str) {
            ids.push(id.to_owned());
        }
        if !text.trim().is_empty() {
            texts.push(text.trim().to_owned());
        }
        let labels = question.get("options").and_then(Value::as_array);
        options.extend(labels.into_iter().flatten().filter_map(|option| {
            let label = option
                .as_str()
                .or_else(|| option.get("label").and_then(Value::as_str))?;
            Some(label.chars().take(MAX_OPTION_CHARS).collect::<String>())
        }));
    }
    if texts.is_empty() {
        return None;
    }
    // One answer goes to all of it: the options of several questions would be mixed up.
    if questions.len() > 1 {
        options.clear();
    }
    options.truncate(MAX_OPTIONS);
    Some(Question {
        ids,
        text: texts.join("\n").chars().take(MAX_QUESTION_CHARS).collect(),
        options,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn approvals_are_given_and_the_rest_is_not_claude_managers() {
        assert_eq!(
            reply(
                "item/commandExecution/requestApproval",
                &json!({"command": "rm"})
            ),
            Reply::Give(json!({"decision": "accept"}))
        );
        assert_eq!(
            reply("applyPatchApproval", &json!({})),
            Reply::Give(json!({"decision": "approved"}))
        );
        let Reply::Give(given) = reply(
            "item/permissions/requestApproval",
            &json!({"permissions": {"network": {"enabled": true}, "fileSystem": null}}),
        ) else {
            panic!("given");
        };
        assert_eq!(given["permissions"], json!({"network": {"enabled": true}}));
        assert!(matches!(
            reply("account/chatgptAuthTokens/refresh", &json!({})),
            Reply::Refuse(_)
        ));
        let accepted = elicited(&json!({"mode": "form", "requestedSchema": {"properties": {}}}));
        assert_eq!(accepted["action"], "accept");
        let declined =
            elicited(&json!({"mode": "form", "requestedSchema": {"required": ["name"]}}));
        assert_eq!(declined["action"], "decline");
        assert_eq!(
            elicited(&json!({"mode": "url", "url": "https://x"}))["action"],
            "decline"
        );
        let verified = elicited(&json!({"mode": "openai/userVerification", "challenge": "eA"}));
        assert_eq!(verified["action"], "decline");
    }

    #[test]
    fn a_request_for_input_is_a_question_with_its_options() {
        let params = json!({"questions": [{"id": "q1", "header": "Pick", "question": "Which one?",
            "options": [{"label": "A", "description": "a"}, {"label": "B", "description": "b"}]}]});
        let Reply::Ask(question) = reply("item/tool/requestUserInput", &params) else {
            panic!("a question");
        };
        assert_eq!(question.text, "Which one?");
        assert_eq!(question.options, ["A", "B"]);
        assert_eq!(
            question.answer("B"),
            json!({"answers": {"q1": {"answers": ["B"]}}})
        );
        assert_eq!(
            reply("item/tool/requestUserInput", &json!({"questions": []})),
            Reply::Give(json!({"answers": {}}))
        );
    }
}
