#![allow(dead_code, unused_imports)]
//! A conversation with `agy` driven as the daemon drives it: the program's lines, a clock, timers
//! that go off when time is advanced, what the daemon keeps, and a viewer that applies every
//! event the way a viewer of the contract does.

mod commands;
mod lab;
mod picture;
mod player;
mod program;
mod sample;
#[path = "../support/viewer.rs"]
mod viewer;

pub use lab::Lab;
pub use picture::{line_of, picture_of};
pub use player::Player;
pub use program::{Program, UNGUARDED, UNSURE};
pub use sample::{Line, Sample};
pub use viewer::Viewer;

use cm_chat::agy::past::AgyPast;
use cm_chat::agy::{
    AgyConfig, AgyConversation, AgyEffects, AgyFact, AgyInput, AgyNews, AgyRequest, AgySaid,
    AgyStart,
};
use cm_chat::conversation::{CommandOutcome, HistoryBoundary, PersonMessages, TimerId};
use cm_chat_proto::desktop::{DesktopTask, DesktopTaskKind};
use cm_chat_proto::{
    CardAsk, ChatEvent, ChatImage, ChatItem, ChatItemsQuery, ChatOpened, ChatRef,
    ConversationState, ImageType, ItemBody, OpenChat, PermissionModeId, Question, Timestamp,
};
use pretty_assertions::assert_eq;
use serde_json::{Value, json};

pub const START_MS: i64 = 1_800_000_000_000;
pub const SESSION: &str = "00000000-0000-4000-8000-000000000001";
const STAND_IN: &str = "33333333-2222-4333-8444-555555555555";

pub fn at(ms: i64) -> Timestamp {
    Timestamp::from_millisecond(ms).expect("a time in range")
}

pub fn image(id: &str) -> ChatImage {
    ChatImage {
        id: id.to_owned(),
        media_type: ImageType::Png,
        bytes: 3,
        thumbnail: None,
    }
}

pub fn config(start: AgyStart) -> AgyConfig {
    let session = match &start {
        AgyStart::Resume { session } | AgyStart::Unheard { session } => session.as_str(),
        AgyStart::New | AgyStart::Fork { .. } => STAND_IN,
    };
    AgyConfig {
        chat: ChatRef {
            instance: "11111111-2222-4333-8444-555555555555"
                .parse()
                .expect("an instance id"),
            session: session.to_owned(),
        },
        epoch: "epoch1".to_owned(),
        cwd: "/home/lab/work".to_owned(),
        title: String::new(),
        start,
        mode: None,
        model: None,
        effort: None,
        person: PersonMessages::AfterTurn,
        models: Vec::new(),
        servers: Vec::new(),
        eager_servers: Vec::new(),
        instructions: None,
        app_version: "0.0.0".to_owned(),
        said: Vec::new(),
    }
}

/// What the relay answers itself (`apps/desktop/guest/agy/modes.py`).
pub const LOOKS: &str = "_claude-manager/look";

/// What `agy` answers that opens the conversation `session`.
pub fn opened(session: &str) -> Value {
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

pub struct Talk {
    pub engine: AgyConversation,
    pub config: AgyConfig,
    pub now: i64,
    pub line: u64,
    pub events: Vec<ChatEvent>,
    pub news: Vec<AgyNews>,
    pub titled: Option<String>,
    pub is_closed: bool,
    /// What the relay finds when it is asked whether the app's plugin is on again.
    pub is_guarded: Option<bool>,
    /// What the daemon keeps.
    pub said: Vec<AgySaid>,
    pub past: AgyPast,
    pub viewer: Viewer,
    pub sent: Vec<Value>,
    /// The numbers of the messages that begin a turn, as the relay is told of them.
    beginnings: Vec<Value>,
    /// What went to and fro, in short.
    pub log: Vec<String>,
    /// The images of each line that had any.
    pub images: Vec<Vec<ChatImage>>,
    taken: usize,
    replies: Vec<CommandOutcome>,
    timers: Vec<(i64, TimerId)>,
    keys: u32,
}

impl Talk {
    pub fn new(config: AgyConfig) -> Self {
        Self::starting_at(START_MS, config)
    }

    pub fn starting_at(now: i64, config: AgyConfig) -> Self {
        let (engine, effects) = AgyConversation::new(at(now), config.clone());
        let viewer = Viewer::from_snapshot(&engine.snapshot());
        let mut talk = Self {
            said: config.said.clone(),
            engine,
            config,
            now,
            line: 0,
            events: Vec::new(),
            news: Vec::new(),
            titled: None,
            is_closed: false,
            is_guarded: Some(false),
            past: AgyPast::default(),
            viewer,
            sent: Vec::new(),
            beginnings: Vec::new(),
            log: Vec::new(),
            images: Vec::new(),
            taken: 0,
            replies: Vec::new(),
            timers: Vec::new(),
            keys: 0,
        };
        talk.take(effects);
        talk
    }

    /// A new conversation, open and idle.
    pub fn started() -> Self {
        Self::started_with(config(AgyStart::New))
    }

    pub fn started_with(config: AgyConfig) -> Self {
        let mut talk = Self::new(config);
        talk.open();
        talk
    }

    /// `agy` takes whatever it is asked until the conversation is open.
    pub fn open(&mut self) {
        self.fact(AgyFact::RelayOpened);
        self.answer_settings();
    }

    /// Answers all but messages, as `agy` does where nothing is wrong.
    pub fn answer_settings(&mut self) {
        loop {
            let asked = self.take_sent();
            let mut has_any = false;
            for line in asked {
                let id = &line["id"];
                match line["method"].as_str().unwrap_or_default() {
                    "initialize" => self.answer(id, json!({ "protocolVersion": 1 })),
                    "session/new" => self.answer(id, opened(SESSION)),
                    "session/load" => {
                        let session = line["params"]["sessionId"].clone();
                        self.answer(id, opened(session.as_str().expect("a name")));
                    }
                    "session/set_mode" | "session/set_config_option" => self.answer(id, json!({})),
                    LOOKS => self.answer(id, json!({ "isOn": self.is_guarded })),
                    _ => continue,
                }
                has_any = true;
            }
            if !has_any {
                return;
            }
        }
    }

    /// The daemon wrote it down.
    pub fn keeps(&mut self, said: AgySaid) {
        match self.said.iter_mut().find(|one| one.id == said.id) {
            Some(known) => *known = said,
            None => self.said.push(said),
        }
    }

    /// The app said that the message of the number `id` begins a turn.
    pub fn begins(&self, id: &Value) -> bool {
        self.beginnings.contains(id)
    }

    pub fn take(&mut self, effects: AgyEffects) {
        let begins = effects.said.iter().any(|said| !said.is_joined);
        for said in effects.said {
            self.keeps(said);
        }
        if let Some(past) = effects.past {
            self.past = past;
        }
        for turn in effects.over {
            self.past.take(turn);
        }
        for event in &effects.events {
            self.viewer.apply(event);
        }
        self.events.extend(effects.events);
        self.news.extend(effects.news);
        self.titled = effects.titled.or(self.titled.take());
        self.replies.extend(effects.reply);
        for request in effects.requests {
            if let AgyRequest::Send(line) | AgyRequest::SendWithImages { line, .. } = &request
                && line["method"] == "session/prompt"
                && begins
            {
                self.beginnings.push(line["id"].clone());
            }
            match request {
                AgyRequest::Send(line) => {
                    self.log
                        .push(format!("  {} app: {}", self.now - START_MS, short(&line)));
                    self.sent.push(line);
                }
                AgyRequest::SendWithImages { line, images } => {
                    let blocks = line["params"]["prompt"].as_array().expect("blocks");
                    let empty = blocks.iter().filter(|block| block["data"] == "").count();
                    assert_eq!(empty, images.len(), "{line}");
                    self.log
                        .push(format!("  {} app: {}", self.now - START_MS, short(&line)));
                    self.images.push(images);
                    self.sent.push(line);
                }
                AgyRequest::StartTimer { id, after } => {
                    let after = i64::try_from(after.as_millis()).expect("a time in range");
                    self.timers.push((self.now + after, id));
                }
                AgyRequest::Close => self.is_closed = true,
            }
        }
    }

    pub fn input(&mut self, input: AgyInput) {
        let effects = self.engine.handle(at(self.now), input);
        self.take(effects);
    }

    pub fn fact(&mut self, fact: AgyFact) {
        if matches!(fact, AgyFact::RelayOpened) {
            self.line = 0;
        }
        self.input(AgyInput::Fact(fact));
    }

    /// The program's next line.
    pub fn feed(&mut self, value: Value) {
        self.log
            .push(format!("  {} agy: {}", self.now - START_MS, short(&value)));
        self.line += 1;
        let line = self.line;
        self.input(AgyInput::Line { line, value });
    }

    /// The message of the number `at`, from 0, is answered: the turn goes on under the next.
    pub fn answers_prompt(&mut self, at: usize) {
        let mut prompts = self.sent.iter();
        let prompt = prompts
            .by_ref()
            .filter(|line| line["method"] == "session/prompt")
            .nth(at);
        let id = prompt.expect("a message")["id"].clone();
        self.answer(&id, json!({ "stopReason": "end_turn" }));
    }

    pub fn answer(&mut self, id: &Value, result: Value) {
        self.feed(json!({ "id": id, "result": result }));
    }

    pub fn refuse(&mut self, id: &Value, code: i64, message: &str) {
        self.feed(json!({ "id": id, "error": { "code": code, "message": message } }));
    }

    pub fn update(&mut self, update: Value) {
        let session = self.session();
        let params = json!({ "sessionId": session, "update": update });
        self.feed(json!({ "method": "session/update", "params": params }));
    }

    pub fn session(&self) -> String {
        self.engine.chat().session.clone()
    }

    /// A piece of a reply.
    pub fn says(&mut self, step: u64, words: &str) {
        self.update(json!({
            "sessionUpdate": "agent_message_chunk",
            "content": { "type": "text", "text": words },
            "messageId": format!("step-{step}"),
        }));
    }

    /// The service's count, as it comes behind each of its answers.
    pub fn counts(&mut self) {
        self.counts_as(110, Some(usage()));
    }

    /// The same: what the conversation takes now, and all that its message took so far.
    pub fn counts_as(&mut self, used: usize, turn: Option<Value>) {
        let mut update = json!({ "sessionUpdate": "usage_update", "used": used, "size": 1000 });
        if let Some(turn) = turn {
            update["_meta"] = json!({ "antigravity": { "turnUsage": turn } });
        }
        self.update(update);
    }

    /// The answer to the message sent last.
    pub fn ends(&mut self, has_usage: bool) {
        let prompt = self.last("session/prompt").expect("a message");
        let mut result = json!({ "stopReason": "end_turn" });
        if has_usage {
            result["usage"] = usage();
        }
        self.answer(&prompt["id"], result);
    }

    /// One whole turn for whatever was sent last.
    pub fn replies(&mut self, step: u64, words: &str) {
        self.says(step, words);
        self.counts();
        self.ends(true);
    }

    /// A tool of the conversation's own, or a subagent's with a colon in its id.
    pub fn call(&mut self, id: &str, name: &str, args: &Value, status: &str) {
        self.update(told(id, name, args, status));
    }

    /// The same, for a command, with what it printed.
    pub fn ran(&mut self, id: &str, command: &str, printed: &str) {
        let mut told = told(
            id,
            "run_command",
            &json!({ "CommandLine": command }),
            "completed",
        );
        let output = format!("Command exited with code 0.\n\nCommand output:\n{printed}\n");
        told["rawOutput"] = json!({ "output": output, "exit_code": 0 });
        self.update(told);
    }

    /// `agy` waits for the person's word on a command.
    pub fn asks(&mut self, request: &str, id: &str, command: &str) {
        self.asks_for(
            request,
            id,
            "run_command",
            &json!({ "CommandLine": command }),
        );
    }

    pub fn asks_for(&mut self, request: &str, id: &str, name: &str, args: &Value) {
        let session = self.session();
        self.feed(json!({
            "id": request,
            "method": "session/request_permission",
            "params": {
                "sessionId": session,
                "toolCall": told(id, name, args, "pending"),
                "options": [
                    { "optionId": "allow", "name": "Allow", "kind": "allow_once" },
                    { "optionId": "deny", "name": "Deny", "kind": "reject_once" },
                ],
            },
        }));
    }

    /// The model asks questions, each with so many options; every other one takes several.
    pub fn asks_questions(&mut self, request: &str, id: &str, questions: &[usize]) {
        let mut fields = json!({});
        for (number, options) in (1..).zip(questions) {
            let options: Value = (1..=*options)
                .map(|value| json!({ "const": value.to_string(), "title": format!("o{value}") }))
                .collect();
            let title = format!("Which {number}?");
            fields[format!("q{number}")] = if number % 2 == 0 {
                json!({ "type": "array", "title": title, "items": { "anyOf": options } })
            } else {
                json!({ "type": "string", "title": title, "oneOf": options })
            };
            fields[format!("q{number}_other")] = json!({ "type": "string", "title": "Other" });
        }
        let session = self.session();
        self.feed(json!({
            "id": request,
            "method": "elicitation/create",
            "params": {
                "sessionId": session,
                "toolCallId": id,
                "mode": "form",
                "message": "The agent asks.",
                "requestedSchema": { "type": "object", "properties": fields },
            },
        }));
    }

    /// The questions of the card that waits first; none where it asks something else.
    pub fn asked_questions(&self) -> Option<Vec<Question>> {
        let card = self.waiting_cards().first().cloned()?;
        let items = self.items();
        let item = items.iter().find(|item| item.id == card)?;
        match &item.body {
            ItemBody::Card(card) => match &card.ask {
                CardAsk::Question { questions, .. } => Some(questions.clone()),
                _ => None,
            },
            _ => None,
        }
    }

    /// Who asks on the card that waits, as it says: none where that is the conversation itself.
    pub fn asker(&self, card: &str) -> Option<String> {
        let items = self.items();
        let item = items.iter().find(|item| item.id == card)?;
        let ItemBody::Card(card) = &item.body else {
            return None;
        };
        let mut words = card.words.iter();
        let words = words.find(|words| words.code.as_deref() == Some("agy_card_subagent"))?;
        let name = words.params.get("agent").and_then(Value::as_str);
        Some(name.unwrap_or_default().to_owned())
    }

    /// The subagents as the panel lists them: their names, how they stand, and their calls.
    pub fn subagents(&self) -> Vec<String> {
        let tasks = self.engine.chat_desktop().tasks.into_iter();
        let tasks = tasks.filter(|task| task.kind == DesktopTaskKind::Agent);
        let line = |task: DesktopTask| {
            let steps = task.steps.iter().map(|step| {
                let command = step.input.as_ref().map(|input| &input["command"]);
                let command = command.and_then(Value::as_str).unwrap_or(&step.tool);
                let refused = if step.is_refused { " refused" } else { "" };
                format!(", {command} {:?}{refused}", step.state)
            });
            let steps: String = steps.collect();
            format!("{:?} {:?}{steps}", task.title, task.state)
        };
        tasks.map(line).collect()
    }

    /// The plan of the card that waits first; none where it asks something else.
    pub fn asked_plan(&self) -> Option<String> {
        let card = self.waiting_cards().first().cloned()?;
        let items = self.items();
        let item = items.iter().find(|item| item.id == card)?;
        match &item.body {
            ItemBody::Card(card) => match &card.ask {
                CardAsk::PlanReview { plan, .. } => Some(plan.clone()),
                _ => None,
            },
            _ => None,
        }
    }

    pub fn answers_plan(&mut self, decision: Value) -> CommandOutcome {
        let card = self.waiting_cards().first().cloned().expect("a card");
        self.answer_card(&card, json!({ "kind": "plan", "decision": decision }))
    }

    /// Answers the card that waits first: for each question its options, by their places, and
    /// words of the person's own; nothing at all skips it.
    pub fn answers_questions(&mut self, given: &[(&[usize], &str)]) -> CommandOutcome {
        let card = self.waiting_cards().first().cloned().expect("a card");
        let questions = self.asked_questions().expect("questions");
        let answers = questions
            .iter()
            .zip(given)
            .map(|(question, (picked, other))| {
                let picked = picked.iter().map(|at| &question.options[*at].label);
                let mut answer = json!({ "labels": picked.collect::<Vec<_>>() });
                if !other.is_empty() {
                    answer["other"] = json!(other);
                }
                answer
            });
        let answers: Vec<Value> = answers.collect();
        let is_skipped = given.is_empty();
        self.answer_card(
            &card,
            json!({ "kind": "question", "answers": answers, "isSkipped": is_skipped }),
        )
    }

    /// The person's word on the card that waits.
    pub fn answers(&mut self, decision: &str, note: Option<&str>) {
        let card = self.waiting_cards().first().cloned().expect("a card");
        let mut answer = json!({ "kind": "permission", "decision": decision });
        if let Some(note) = note {
            answer["note"] = json!(note);
        }
        self.answer_card(&card, answer).expect("an answer");
    }

    /// What `agy` was answered on its question `request`.
    pub fn answered(&self, request: &str) -> Option<Value> {
        let mut answers = self.sent.iter().filter(|line| line["id"] == request);
        let answer = answers.next().map(|line| line["result"].clone());
        assert!(answers.next().is_none(), "{request} was answered twice");
        answer
    }

    /// An error of `agy`'s, among the words of the reply, and the end of the turn.
    pub fn fails(&mut self, step: u64, error: &str) {
        let words = format!("\n⚠ agent executor error: generating and executing: {error}\n");
        self.says(step, &words);
        self.ends(false);
    }

    pub fn take_sent(&mut self) -> Vec<Value> {
        let new = self.sent[self.taken..].to_vec();
        self.taken = self.sent.len();
        new
    }

    /// The words of every message the program was given.
    pub fn prompts(&self) -> Vec<String> {
        let prompts = self.sent.iter();
        let prompts = prompts.filter(|line| line["method"] == "session/prompt");
        prompts
            .map(|line| {
                let blocks = line["params"]["prompt"].as_array().expect("blocks");
                let words = blocks.iter().find(|block| block["type"] == "text");
                words.map_or("", |block| block["text"].as_str().unwrap_or_default())
            })
            .map(str::to_owned)
            .collect()
    }

    pub fn last(&self, method: &str) -> Option<Value> {
        let mut sent = self.sent.iter().rev();
        sent.find(|line| line["method"] == method).cloned()
    }

    pub fn advance(&mut self, ms: i64) {
        self.advance_to(self.now + ms);
    }

    pub fn next_timer(&self) -> Option<i64> {
        self.timers.iter().map(|(due, _)| *due).min()
    }

    pub fn advance_to(&mut self, until: i64) {
        loop {
            self.timers.sort();
            let Some(&(due, timer)) = self.timers.first().filter(|(due, _)| *due <= until) else {
                break;
            };
            self.timers.remove(0);
            self.now = due.max(self.now);
            self.input(AgyInput::Timer(timer));
        }
        self.now = until.max(self.now);
    }

    /// The conversation taken up by another engine, with another program, as the daemon does it.
    pub fn taken_up(mut self) -> Self {
        // It writes that down while the turn runs.
        if let Some(said) = self.engine.unfinished() {
            self.keeps(said);
        }
        let now = at(self.now);
        let waiting = self.engine.waiting();
        let withdrawn = self.engine.withdrawn(now);
        let limit = self.engine.usage_limit().cloned();
        let is_unseen = self.engine.has_unseen_end();
        let session = self.session();
        let mut config = self.config.clone();
        config.chat = self.engine.chat().clone();
        config.start = match (session == STAND_IN, self.engine.has_run()) {
            (true, _) => self.config.start.clone(),
            (false, true) => AgyStart::Resume { session },
            (false, false) => AgyStart::Unheard { session },
        };
        config.said = self.said.clone();
        config.epoch = format!("{}+", self.config.epoch);
        let mut next = Self::starting_at(self.now, config);
        next.keys = self.keys;
        next.past = self.past;
        next.log = self.log;
        next.engine.take_up_withdrawn(now, withdrawn);
        let effects = next.engine.restore(now, waiting, limit, is_unseen);
        next.take(effects);
        next
    }

    pub fn items(&self) -> Vec<ChatItem> {
        self.viewer.ordered().into_iter().cloned().collect()
    }

    /// Everything of the conversation, as a viewer that scrolls all the way up is given it: from
    /// memory first, then from the past the daemon keeps.
    pub fn everything(&mut self) -> Vec<ChatItem> {
        const PAGE: u32 = 50;
        let snapshot = self.engine.snapshot();
        let mut pages = vec![snapshot.items];
        let mut cursor = snapshot.earlier;
        while let Some(before) = cursor {
            let query = ChatItemsQuery {
                chat: self.engine.chat().clone(),
                cursor: before,
                limit: Some(PAGE),
            };
            let page = self.engine.items_before(&query);
            cursor = page.earlier;
            pages.push(page.items);
        }
        let mut before = match self.engine.history_boundary() {
            HistoryBoundary::None => None,
            HistoryBoundary::Before { item, .. } => Some(item),
            other => panic!("{other:?}"),
        };
        while let Some(item) = before {
            let page = self.past.page(Some(&item), Some(PAGE));
            let page = page.unwrap_or_else(|| panic!("the past has no {item}"));
            before = page.earlier;
            pages.push(page.items);
        }
        pages.reverse();
        pages.concat()
    }

    pub fn state(&self) -> ConversationState {
        self.viewer.status.as_ref().expect("a status").state
    }

    /// The cards the program waits on the person for.
    pub fn waiting_cards(&self) -> Vec<String> {
        let is_waiting = |item: &ChatItem| match &item.body {
            ItemBody::Card(card) => card.is_waited_for(),
            _ => false,
        };
        let items = self.items().into_iter().filter(is_waiting);
        items.map(|item| item.id).collect()
    }

    /// The conversation in words, one line for each thing in it, and how it stands.
    pub fn picture(&mut self) -> Vec<String> {
        self.check();
        picture_of(&self.viewer)
    }

    /// The screen put together from the events is the one a viewer that opens now is given.
    pub fn check(&mut self) {
        let request = OpenChat {
            chat: self.engine.chat().clone(),
            epoch: None,
            after: None,
        };
        let (opened, effects) = self.engine.open(at(self.now), &request);
        self.take(effects);
        let ChatOpened::Snapshot(snapshot) = opened else {
            panic!("no snapshot");
        };
        let given = Viewer::from_snapshot(&snapshot).seen();
        let mut seen = self.viewer.seen();
        seen.end = None;
        if snapshot.earlier.is_some() || given.items.len() < seen.items.len() {
            let is_given = |item: &ChatItem| given.items.iter().any(|other| other.id == item.id);
            seen.items.retain(is_given);
        }
        assert_eq!(seen, given);
    }
}

/// A line as one reads it.
fn short(line: &Value) -> String {
    let update = &line["params"]["update"];
    let words = [
        &line["method"],
        &line["id"],
        &line["params"]["prompt"][0]["text"],
        &line["result"]["stopReason"],
        &line["result"]["outcome"]["optionId"],
        &update["sessionUpdate"],
        &update["messageId"],
        &update["toolCallId"],
        &update["status"],
        &update["content"]["text"],
    ];
    let words = words.iter().filter(|word| !word.is_null());
    let words = words.map(|word| {
        word.as_str()
            .map_or_else(|| word.to_string(), str::to_owned)
    });
    words
        .collect::<Vec<_>>()
        .join(" ")
        .replace("session/update ", "")
}

fn told(id: &str, name: &str, args: &Value, status: &str) -> Value {
    json!({
        "sessionUpdate": if status == "in_progress" { "tool_call" } else { "tool_call_update" },
        "toolCallId": id, "name": name, "args": args, "rawInput": args, "status": status,
        "kind": "execute", "title": name,
    })
}

pub fn usage() -> Value {
    json!({ "inputTokens": 100, "outputTokens": 10, "cachedReadTokens": 0, "cachedWriteTokens": 0, "thoughtTokens": 4 })
}
