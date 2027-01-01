//! A made-up `agy acp`. What it does with a message is told by the message's first word:
//!
//! - `hold`: it says a word and goes on, until it is stopped
//! - `ask`: it asks for a command, and is done once it has the person's word
//! - `work`: it runs a command until it reads another message, or is stopped
//! - `behind`: it leaves a command running in the background
//! - `crash`: it ends as soon as it has read it
//! - `refuse`: the service does not take the key
//! - `name`: it gives the conversation a name behind the turn
//! - anything else: it says the words back

use std::collections::HashMap;

use serde_json::{Value, json};

const KEY_REFUSED: &str = "\n⚠ agent executor error: generating and executing: Error 400, Message: \
                           API key not valid. Please pass a valid API key., Status: \
                           INVALID_ARGUMENT, Details: []\n";

/// What an account's `agy` keeps of its conversations, by their names.
pub(super) type Pasts = HashMap<String, Vec<Value>>;

#[derive(Debug, Default)]
pub(super) struct Agy {
    session: String,
    /// The number of the message its turn is of.
    turn: Option<Value>,
    /// The call it waits for the person's word on.
    asks: Option<String>,
    /// The call it is at work on.
    works: Option<String>,
    behind: Vec<String>,
    steps: u64,
    /// It is in the midst of a step.
    is_speaking: bool,
}

/// What came of a line.
#[derive(Debug, Default)]
pub(super) struct Said {
    pub(super) lines: Vec<Value>,
    pub(super) has_crashed: bool,
}

pub(super) fn text_of(prompt: &Value) -> String {
    let blocks = prompt.as_array().into_iter().flatten();
    let texts: Vec<&str> = blocks.filter_map(|block| block["text"].as_str()).collect();
    texts.join(" ")
}

/// One that only another way to sign in has.
pub(super) const GONE_MODEL: &str = "gemini-2-xenon";

fn usage() -> Value {
    json!({ "inputTokens": 100, "outputTokens": 10, "cachedReadTokens": 0, "cachedWriteTokens": 0, "thoughtTokens": 0, "totalTokens": 110 })
}

pub(super) fn piece(kind: &str, words: &str) -> Value {
    json!({ "sessionUpdate": kind, "content": { "type": "text", "text": words } })
}

fn call(id: &str, command: &str, status: &str) -> Value {
    let args = json!({ "CommandLine": command });
    let kind = if status == "in_progress" {
        "tool_call"
    } else {
        "tool_call_update"
    };
    json!({
        "sessionUpdate": kind, "toolCallId": id, "name": "run_command", "args": args,
        "rawInput": args, "status": status, "kind": "execute", "title": command,
    })
}

fn opened(session: &str) -> Value {
    let rows = |rows: &[&str]| -> Value {
        rows.iter()
            .map(|row| json!({ "value": row, "name": row }))
            .collect()
    };
    json!({
        "sessionId": session,
        "models": { "availableModels": [{ "modelId": "gemini-4-neon-high" }, { "modelId": "gemini-4-neon-low" }] },
        "modes": { "currentModeId": "default" },
        "configOptions": [
            { "id": "model", "currentValue": "gemini-4-neon", "options": rows(&["gemini-4-neon", "gemini-3-argon"]) },
            { "id": "thought_level", "currentValue": "high", "options": rows(&["low", "high"]) },
            { "id": "mode", "currentValue": "default" },
        ],
    })
}

impl Agy {
    pub(super) fn session(&self) -> &str {
        &self.session
    }

    pub(super) fn behind(&self) -> usize {
        self.behind.len()
    }

    fn update(&self, update: &Value) -> Value {
        let params = json!({ "sessionId": self.session, "update": update });
        json!({ "method": "session/update", "params": params })
    }

    fn says(&mut self, past: &mut Vec<Value>, words: &str) -> Value {
        self.steps += 1;
        let mut said = piece("agent_message_chunk", words);
        said["messageId"] = json!(format!("step-{}", self.steps));
        past.push(said.clone());
        self.update(&said)
    }

    /// The words, the service's count of them and the end of the turn.
    fn replies(&mut self, past: &mut Vec<Value>, words: &str) -> Vec<Value> {
        let mut count = json!({ "sessionUpdate": "usage_update", "used": 110, "size": 1_048_576 });
        count["_meta"] = json!({ "antigravity": { "turnUsage": usage() } });
        let said = self.says(past, words);
        let mut lines = vec![self.update(&count), said];
        if self.behind.is_empty()
            && let Some(id) = self.turn.take()
        {
            let result = json!({ "stopReason": "end_turn", "usage": usage() });
            lines.push(json!({ "id": id, "result": result }));
        }
        lines
    }

    /// Reads `line`; `next` is a name nobody has yet.
    pub(super) fn hear(&mut self, line: &Value, pasts: &mut Pasts, next: &str) -> Said {
        let id = &line["id"];
        let (method, params) = (line["method"].as_str(), &line["params"]);
        let answer = |result: Value| vec![json!({ "id": id, "result": result })];
        let lines = match method {
            Some("initialize") => answer(json!({ "protocolVersion": 1 })),
            Some("session/new") => {
                next.clone_into(&mut self.session);
                answer(opened(next))
            }
            Some("session/fork") => {
                let asked = params["sessionId"].as_str().unwrap();
                let step = &params["_meta"]["jetbrains"]["air"]["fork"]["messageId"];
                let past = pasts[asked].iter();
                let past = past.take_while(|told| step.is_null() || told["messageId"] != *step);
                let past = past.cloned().collect();
                pasts.insert(next.to_owned(), past);
                answer(opened(next))
            }
            Some("session/load") => self.load(id, params["sessionId"].as_str().unwrap(), pasts),
            Some("session/set_config_option") if params["value"] == GONE_MODEL => {
                let error = json!({ "code": -32602, "message": "Unknown model" });
                vec![json!({ "id": id, "error": error })]
            }
            Some("session/prompt") => return self.prompt(id, &params["prompt"], pasts),
            Some("session/cancel") => self.cancel(pasts),
            // The relay's own answer: the app's plugin is off.
            Some("_claude-manager/look") => answer(json!({ "isOn": false })),
            Some(_) => answer(json!({})),
            None => self.is_told(&line["result"], pasts),
        };
        Said {
            lines,
            has_crashed: false,
        }
    }

    fn load(&mut self, id: &Value, asked: &str, pasts: &Pasts) -> Vec<Value> {
        let Some(past) = pasts.get(asked).filter(|past| !past.is_empty()) else {
            let error = json!({ "code": -32002, "message": "Resource not found" });
            return vec![json!({ "id": id, "error": error })];
        };
        asked.clone_into(&mut self.session);
        self.steps = past.len() as u64;
        let mut lines: Vec<Value> = past.iter().map(|told| self.update(told)).collect();
        lines.push(json!({ "id": id, "result": opened(asked) }));
        lines
    }

    fn prompt(&mut self, id: &Value, prompt: &Value, pasts: &mut Pasts) -> Said {
        let text = text_of(prompt);
        let past = pasts.entry(self.session.clone()).or_default();
        past.push(piece("user_message_chunk", &text));
        self.steps += 1;
        self.is_speaking = false;
        // One it left without an answer has it as the next is read.
        let before = self.turn.replace(id.clone());
        let before = before.map(|id| json!({ "id": id, "result": { "stopReason": "end_turn" } }));
        let mut lines: Vec<Value> = before.into_iter().collect();
        if let Some(call_id) = self.works.take() {
            lines.push(self.update(&call(&call_id, "pnpm test", "completed")));
        }
        lines.push(
            self.update(&json!({ "sessionUpdate": "usage_update", "used": 0, "size": 1_048_576 })),
        );
        let mut has_crashed = false;
        match text.split(' ').next() {
            Some("hold") => {
                lines.push(self.says(past, "Working on it."));
                self.is_speaking = true;
            }
            Some("crash") => has_crashed = true,
            Some("ask") => {
                let call_id = format!("call-{}", self.steps);
                lines.push(self.update(&call(&call_id, "touch made.txt", "in_progress")));
                lines.push(json!({
                    "id": format!("ask-{call_id}"),
                    "method": "session/request_permission",
                    "params": {
                        "sessionId": self.session,
                        "toolCall": call(&call_id, "touch made.txt", "pending"),
                        "options": [
                            { "optionId": "allow", "name": "Allow", "kind": "allow_once" },
                            { "optionId": "deny", "name": "Deny", "kind": "reject_once" },
                        ],
                    },
                }));
                self.asks = Some(call_id);
            }
            Some("work") => {
                let call_id = format!("call-{}", self.steps);
                lines.push(self.update(&call(&call_id, "pnpm test", "in_progress")));
                self.works = Some(call_id);
            }
            Some("behind") => {
                let call_id = format!("call-{}", self.steps);
                lines.push(self.update(&call(&call_id, "pnpm dev", "in_progress")));
                self.behind.push(call_id);
                lines.extend(self.replies(past, "The server runs."));
            }
            Some("refuse") => lines.extend(self.replies(past, KEY_REFUSED)),
            Some("name") => {
                lines.extend(self.replies(past, "It has one."));
                let name = json!({ "sessionUpdate": "session_info_update", "title": "A name" });
                lines.push(self.update(&name));
            }
            _ => lines.extend(self.replies(past, &format!("You said: {text}"))),
        }
        Said { lines, has_crashed }
    }

    /// The real one keeps a step that it was stopped in, and tells nothing of it again.
    pub(super) fn step_is_stopped(&mut self, pasts: &mut Pasts) {
        if std::mem::take(&mut self.is_speaking)
            && let Some(past) = pasts.get_mut(&self.session)
        {
            let step = json!(format!("step-{}", self.steps));
            past.retain(|told| told["messageId"] != step);
        }
    }

    fn cancel(&mut self, pasts: &mut Pasts) -> Vec<Value> {
        self.step_is_stopped(pasts);
        let calls: Vec<String> = self
            .asks
            .take()
            .into_iter()
            .chain(self.works.take())
            .chain(self.behind.drain(..))
            .collect();
        let calls = calls
            .iter()
            .map(|id| self.update(&call(id, "it", "failed")));
        let mut lines: Vec<Value> = calls.collect();
        if let Some(id) = self.turn.take() {
            lines.push(json!({ "id": id, "result": { "stopReason": "cancelled" } }));
        }
        lines
    }

    fn is_told(&mut self, told: &Value, pasts: &mut Pasts) -> Vec<Value> {
        let Some(id) = self.asks.take() else {
            return Vec::new();
        };
        let is_allowed = told["outcome"]["optionId"] == "allow";
        let mut ran = call(
            &id,
            "touch made.txt",
            if is_allowed { "completed" } else { "failed" },
        );
        if is_allowed {
            ran["rawOutput"] = json!({ "output": "Command exited with code 0.\n", "exit_code": 0 });
        } else {
            let why = "permission check failed for command: user denied permission to run command";
            ran["content"] =
                json!([{ "type": "content", "content": { "type": "text", "text": why } }]);
        }
        let mut lines = vec![self.update(&ran)];
        let past = pasts.entry(self.session.clone()).or_default();
        lines.extend(self.replies(past, if is_allowed { "Made." } else { "Then not." }));
        lines
    }
}
