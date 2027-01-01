//! What the app server says: answers, requests and notifications, and how a turn ends.

use cm_proto::{CrewActivityKind, CrewQuestionTo, TeamJobItem};
use jiff::Timestamp;
use serde_json::Value;

use super::super::super::program::process::status_words;
use super::super::super::{End, Output, ends, quota};
use super::super::items;
use super::super::open;
use super::super::requests::{self, Reply};
use super::super::rpc::{Incoming, Refused};
use super::commands::Seen;
use super::{Asked, Expecting, Outcome, Run, Turn};
use crate::team::live::claude::field;

impl Run<'_> {
    pub(super) async fn heard(&mut self, incoming: Incoming) -> Option<Outcome> {
        if !matches!(incoming, Incoming::Ended(_)) && self.quiet.heard() {
            self.say(Output::Heard).await;
        }
        match incoming {
            Incoming::Answer { id, result } => match self.expecting.remove(&id)? {
                Expecting::Turn => self.turn_answered(result).await,
                Expecting::Steer(message) => {
                    self.steer_answered(&message, result).await;
                    None
                }
                Expecting::Interrupt => None,
                Expecting::Terminals(waited_for) => {
                    self.terminals_listed(&waited_for, result).await;
                    None
                }
            },
            Incoming::Notice { method, params } => self.notice(&method, &params).await,
            Incoming::Request { id, method, params } => {
                self.request(id, &method, &params).await;
                None
            }
            Incoming::Stderr(lines) => {
                if !lines.is_empty() {
                    self.say(Output::Items(lines)).await;
                }
                None
            }
            Incoming::Ended(status) => {
                let stderr = self.rpc.take().map(|rpc| rpc.stderr());
                let was_paused = self.pause_at.is_some();
                if was_paused {
                    return Some(Outcome::End(End::Paused));
                }
                self.turn.as_ref()?;
                let said = stderr.unwrap_or_default();
                let end = ends::of_exit(&status_words(status), said.trim(), true);
                Some(Outcome::End(end))
            }
        }
    }

    async fn turn_answered(&mut self, result: Result<Value, Refused>) -> Option<Outcome> {
        match result {
            Ok(answer) => {
                self.owes_no_commit = false;
                let id = answer
                    .get("turn")
                    .and_then(|turn| field(turn, "id"))
                    .map(str::to_owned);
                self.turn_has_id(id).await;
                None
            }
            Err(refused) if self.tier.is_some() && ends::refuses_tier(&refused.message) => {
                Some(Outcome::WithoutTier)
            }
            Err(refused) if self.sends_policy && refuses_policy(&refused.message) => {
                // As the thread has it then, which it said when it opened.
                self.sends_policy = false;
                self.turn = None;
                self.steps.clear();
                self.turn_again().await;
                None
            }
            Err(refused) => Some(Outcome::End(ends::of_turn(&refused.message))),
        }
    }

    async fn turn_has_id(&mut self, id: Option<String>) {
        let Some(id) = id else {
            return;
        };
        let Some(turn) = &mut self.turn else {
            return;
        };
        if turn.id.is_some() {
            return;
        }
        turn.id = Some(id.clone());
        if turn.is_interrupted {
            self.ask_to_interrupt(&id).await;
        } else {
            self.steer_waiting().await;
        }
    }

    async fn steer_answered(&mut self, id: &str, result: Result<Value, Refused>) {
        let Err(refused) = result else {
            return;
        };
        // The turn ended, or takes no steering: the message begins the next.
        tracing::debug!(
            code = refused.code,
            "codex did not take a message into its turn"
        );
        if let Some(at) = self.steered.iter().position(|message| message.id == id) {
            let message = self.steered.remove(at);
            self.waiting.push_back(message);
            self.next_turn().await;
        }
    }

    async fn request(&mut self, id: Value, method: &str, params: &Value) {
        let reply = requests::reply(method, params);
        let Some(rpc) = &mut self.rpc else {
            return;
        };
        match reply {
            Reply::Give(answer) => rpc.answer(&id, answer).await,
            Reply::Refuse(why) => rpc.refuse(&id, why).await,
            Reply::Ask(question) => {
                let (text, options) = (question.text.clone(), question.options.clone());
                self.asked = Some(Asked { id, question });
                self.say(Output::Asked {
                    text,
                    options,
                    to: CrewQuestionTo::Lead,
                    is_open: true,
                })
                .await;
                // What waits already is the answer.
                if self.pause_at.is_some() {
                    self.interrupt().await;
                } else if let Some(message) = self.waiting.pop_front()
                    && let Some(asked) = self.asked.take()
                {
                    let answer = asked.question.answer(message.text.trim());
                    if let Some(rpc) = &mut self.rpc {
                        rpc.answer(&asked.id, answer).await;
                    }
                    self.say(Output::Delivered { id: message.id }).await;
                }
            }
        }
    }

    async fn notice(&mut self, method: &str, params: &Value) -> Option<Outcome> {
        if method == "account/rateLimits/updated" {
            let windows = params
                .get("rateLimits")
                .map_or_else(Vec::new, |limits| quota::of_codex(limits, Timestamp::now()));
            if !windows.is_empty() {
                self.windows.clone_from(&windows);
                self.say(Output::Quota(windows)).await;
            }
            return None;
        }
        // A helper's own thread is no part of this one.
        if field(params, "threadId").is_some_and(|thread| thread != self.thread) {
            return None;
        }
        match method {
            "turn/started" => {
                let id = params
                    .get("turn")
                    .and_then(|turn| field(turn, "id"))
                    .map(str::to_owned);
                self.turn_has_id(id).await;
                None
            }
            "item/started" | "item/completed" => {
                if let Some(item) = params.get("item") {
                    let turn = field(params, "turnId");
                    let is_late = turn.is_some_and(|turn| self.over.contains(turn));
                    self.item(item, method == "item/completed", is_late).await;
                }
                None
            }
            "item/commandExecution/terminalInteraction" => {
                if let Some(id) = field(params, "itemId") {
                    self.commands.looked_at(id);
                    self.steps.take_up(id);
                    if let Some((kind, text)) = self.steps.now() {
                        self.activity(kind, text).await;
                    }
                }
                None
            }
            "turn/plan/updated" => {
                if let Some(todos) = items::plan(params) {
                    self.say(Output::Items(vec![todos])).await;
                }
                None
            }
            "thread/tokenUsage/updated" => {
                let last = params.get("tokenUsage").and_then(|usage| usage.get("last"));
                let count = |key: &str| last?.get(key)?.as_u64();
                self.tokens = (count("inputTokens"), count("outputTokens"));
                None
            }
            "error" => {
                self.error(params).await;
                None
            }
            // Such as a service tier the model does not offer, which Codex then leaves out.
            "warning" => {
                if let Some(text) = field(params, "message") {
                    let notice = TeamJobItem::Notice {
                        text: ends::detail(text),
                        is_error: false,
                    };
                    self.say(Output::Items(vec![notice])).await;
                }
                None
            }
            "turn/completed" => self.turn_completed(params).await,
            "thread/settings/updated" => {
                let policy = params
                    .get("threadSettings")
                    .and_then(|settings| settings.get("sandboxPolicy"));
                if let Some(policy) = policy {
                    self.sandbox_is(open::is_restricted(policy), open::is_sandboxed(policy))
                        .await;
                }
                None
            }
            "thread/closed" => {
                self.turn.as_ref()?;
                Some(Outcome::End(End::Exited {
                    detail: "codex closed the conversation".into(),
                }))
            }
            _ => None,
        }
    }

    /// `is_late`: it is of a turn that is over, whose words are not what this one came to.
    async fn item(&mut self, item: &Value, is_done: bool, is_late: bool) {
        match self.commands.see(item, is_done) {
            Seen::Now => {
                for id in self.commands.left() {
                    self.steps.leave(id);
                }
            }
            // It says nothing of what is done now.
            Seen::Earlier => {
                let items = self.items.read(item, is_done);
                self.say(Output::Items(items)).await;
                return;
            }
            // The end of its turn said so.
            Seen::Stopped => return,
        }
        match field(item, "type") {
            Some("userMessage") => {
                self.turn_input = None;
                self.began().await;
                if let Some(id) = field(item, "clientId") {
                    self.read(id).await;
                }
                return;
            }
            Some("agentMessage") if is_done && !is_late => {
                field(item, "text")
                    .unwrap_or_default()
                    .clone_into(&mut self.last_words);
                let asked = item.get("questions").and_then(Value::as_array);
                if let Some(question) = asked.and_then(|asked| requests::of_questions(asked)) {
                    self.say(Output::Asked {
                        text: question.text,
                        options: question.options,
                        to: CrewQuestionTo::Lead,
                        is_open: false,
                    })
                    .await;
                }
            }
            _ => {}
        }
        let items = self.items.read(item, is_done);
        if std::mem::take(&mut self.is_retrying)
            && let Some((kind, text)) = self.steps.turn_began()
        {
            self.activity(kind, text).await;
        }
        for item in &items {
            if let Some((kind, text)) = self.steps.see(item) {
                self.activity(kind, text).await;
            }
        }
        if !items.is_empty() {
            self.say(Output::Items(items)).await;
        }
        self.pause_if_free().await;
    }

    /// The thread has what the run began with, and the messages in it.
    async fn began(&mut self) {
        if std::mem::take(&mut self.is_untold) {
            self.name_thread().await;
            let thread = self.thread.clone();
            self.say(Output::Session(thread)).await;
        }
        for id in std::mem::take(&mut self.carried) {
            self.say(Output::Delivered { id }).await;
        }
    }

    /// The thread has message `id`: the worker reads it.
    async fn read(&mut self, id: &str) {
        if let Some(at) = self.steered.iter().position(|message| message.id == id) {
            self.steered.remove(at);
            self.say(Output::Delivered { id: id.to_owned() }).await;
        }
    }

    /// An error of the turn; the one that ends it comes again with the turn's end.
    async fn error(&mut self, params: &Value) {
        let will_retry = params.get("willRetry").and_then(Value::as_bool) == Some(true);
        let message = params
            .get("error")
            .and_then(|error| field(error, "message"))
            .unwrap_or_default()
            .to_owned();
        let notice = TeamJobItem::Notice {
            text: ends::detail(&message),
            is_error: !will_retry,
        };
        self.say(Output::Items(vec![notice])).await;
        if will_retry {
            self.is_retrying = true;
            let text = Some(ends::detail(&message));
            self.activity(CrewActivityKind::Retrying, text).await;
        }
    }

    async fn turn_completed(&mut self, params: &Value) -> Option<Outcome> {
        let turn = params.get("turn").unwrap_or(&Value::Null);
        let is_ours = match (&self.turn, field(turn, "id")) {
            (Some(Turn { id: Some(id), .. }), Some(ended)) => id == ended,
            (Some(_), _) => true,
            (None, _) => false,
        };
        if !is_ours {
            return None;
        }
        self.turn = None;
        self.over.extend(field(turn, "id").map(str::to_owned));
        self.interrupt_until = None;
        self.asked = None;
        self.is_retrying = false;
        self.steps.clear();
        let waited_for = self.commands.turn_ended();
        let error = turn.get("error").filter(|error| !error.is_null());
        let text = std::mem::take(&mut self.last_words);
        let is_failed = field(turn, "status") == Some("failed");
        let (input_tokens, output_tokens) = std::mem::take(&mut self.tokens);
        let finished = TeamJobItem::Finished {
            is_error: is_failed,
            text: text.clone(),
            duration_ms: turn.get("durationMs").and_then(Value::as_u64),
            input_tokens,
            output_tokens,
        };
        self.say(Output::Items(vec![finished])).await;
        // What the server took and the thread did not get goes into the next turn.
        self.steered_wait();
        match field(turn, "status") {
            Some("failed") => {
                let said = error
                    .and_then(|error| field(error, "message"))
                    .unwrap_or_default();
                if self.tier.is_some() && ends::refuses_tier(said) {
                    return Some(Outcome::WithoutTier);
                }
                Some(Outcome::End(self.failed(error)))
            }
            Some("interrupted") => {
                if self.pause_at.is_some() {
                    return Some(Outcome::End(End::Paused));
                }
                self.end_commands(waited_for).await;
                self.next_turn().await;
                None
            }
            _ => {
                if let Some(end) = ends::of_answer(&text) {
                    return Some(Outcome::End(end));
                }
                self.began().await;
                self.say(Output::TurnEnded {
                    text: Some(text).filter(|text| !text.trim().is_empty()),
                })
                .await;
                if self.pause_at.is_some() {
                    return Some(Outcome::End(End::Paused));
                }
                self.next_turn().await;
                None
            }
        }
    }

    fn failed(&self, error: Option<&Value>) -> End {
        let words = |key: &str| {
            error
                .and_then(|error| field(error, key))
                .unwrap_or_default()
                .to_owned()
        };
        let info = error
            .and_then(|error| error.get("codexErrorInfo"))
            .unwrap_or(&Value::Null);
        match ends::of_codex(&words("message"), info, &words("additionalDetails")) {
            // Its own words first; else what it last said of its windows.
            End::Limit {
                until: None,
                detail,
            } => End::Limit {
                until: self
                    .windows
                    .iter()
                    .filter(|window| window.is_limited)
                    .filter_map(|window| window.resets_at)
                    .max(),
                detail,
            },
            end => end,
        }
    }
}

/// Whether a refused `turn/start` objects to the sandbox or the approvals it said.
fn refuses_policy(message: &str) -> bool {
    let lowered = message.to_lowercase();
    ["sandbox", "approval"]
        .iter()
        .any(|word| lowered.contains(word))
}
