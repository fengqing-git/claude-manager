//! A made-up `agy acp`: it keeps a conversation, tells all of it again when that is loaded, and
//! takes messages, stops and answers the way the official one was recorded to.

use std::collections::{BTreeSet, VecDeque};

use serde_json::{Value, json};

use super::{LOOKS, Talk, opened, told};

const MARK: &str = "\n⚠ agent executor error: generating and executing: ";
const REFUSED: i64 = -32603;
/// The relay's, for a message into a turn, while a terminal has the conversation open.
const NOT_INTO_TURN: i64 = -32097;
/// `agy` cannot read a picture of the message.
const NOT_A_PICTURE: i64 = -32602;
const ASKS: &str = "ask_question";
const WRITES: &str = "write_file";
const SENDS_OFF: &str = "invoke_subagent";
const MANAGES: &str = "manage_subagents";
const TOOL: &str = "call_mcp_tool";
const PLAN_FILE: &str = "/home/me/.gemini/antigravity-cli/brain/1/plan.md";
/// Those it takes wherever they stand.
const COMMANDS: [&str; 6] = [
    "/goal",
    "/plan",
    "/learn",
    "/schedule",
    "/browser",
    "/grill-me",
];

#[derive(Debug, Clone)]
struct Call {
    id: String,
    command: String,
    /// The options of each question it asks the person, in place of a command.
    questions: Vec<usize>,
    /// Its request for the person's word, until that came.
    request: Option<String>,
    /// Where it stands in the past.
    at: usize,
}

/// A command that goes on while the model does something else, or nothing.
#[derive(Debug)]
struct Behind {
    call: Call,
    /// Of one like that `agy` answers the message all the same.
    is_daemon: bool,
}

/// A subagent at work. What it does is told, and that it was this one is not.
#[derive(Debug)]
struct Helper {
    id: String,
    /// Of one that a subagent sent off, the name of the one it works for.
    name: String,
    /// The model is not told when it is done.
    is_others: bool,
    call: Option<Call>,
}

/// What the service was asked with and gave under one message, all in all.
#[derive(Debug, Clone, Copy, Default)]
struct Used {
    asked: usize,
    given: usize,
}

impl Used {
    fn told(self) -> Value {
        json!({ "inputTokens": self.asked, "outputTokens": self.given, "cachedReadTokens": 0, "cachedWriteTokens": 0, "thoughtTokens": 0 })
    }
}

#[derive(Debug, Default)]
struct Turn {
    /// The numbers of the messages in it that have no answer yet; none where the model was woken
    /// with every message answered.
    prompts: VecDeque<Value>,
    call: Option<Call>,
    /// The words of the step that is being said.
    words: String,
    used: Used,
    has_joined: bool,
    /// The model did not read its last message yet.
    has_unread: bool,
    /// The model said all it had to, and its message has no answer for what goes on behind.
    is_resting: bool,
    /// Its request failed with a message behind it: nothing but a stop ends it.
    is_stuck: bool,
}

/// What it keeps outlives its processes; the turn that runs does not.
#[derive(Debug, Default)]
pub struct Program {
    session: Option<String>,
    /// What a load tells, as updates.
    past: Vec<Value>,
    /// Where in it the last message's turn begins.
    turn_from: usize,
    step: u64,
    turn: Option<Turn>,
    behind: Vec<Behind>,
    helpers: Vec<Helper>,
    sent_off: u32,
    calls: u32,
    requests: u32,
    has_dropped_unread: bool,
    /// The person's messages it was given, without the character that nobody sees.
    asked: Vec<String>,
    /// The commands it took in them.
    commands: Vec<&'static str>,
    /// It has the model plan. A program that opens the conversation anew does not.
    is_planning: bool,
    /// What it was sent together with a stop comes too early.
    is_stopping: bool,
    /// So many of the next messages for a turn that runs are turned down.
    to_turn_down: u32,
    /// The words of those that were, oldest first.
    turned_down: Vec<String>,
    /// How many it had been asked by then.
    turned_down_at: Vec<usize>,
    /// It will not be set to another mode, nor take a message with pictures.
    pub refuses_modes: bool,
    pub refuses_pictures: bool,
    refused_modes: usize,
    never_planned: usize,
    /// What waited as it would not be set to the mode for that, until the person says so.
    unagreed: BTreeSet<String>,
    /// What of it was sent all the same.
    sent_unagreed: Vec<String>,
    /// The relay turns down what is to be planned, with this code: nothing guards a plan, or
    /// nobody can tell.
    pub unguarded: Option<i64>,
    /// What was turned down for that and waits no more: it stands there as one that did not go.
    pub not_sent: Vec<String>,
    refused_plans: usize,
    /// The words of those that were to begin a turn.
    refused_to_begin: Vec<String>,
    /// How many of those as nothing guards a plan for sure.
    refused_for_sure: usize,
    /// What was to be planned while nothing guarded that, until the person says so.
    unplanned: BTreeSet<String>,
    /// What of it was sent in another mode all the same.
    sent_unplanned: Vec<String>,
}

/// The relay's, for a message in the mode for plans: nothing would keep the model from changing
/// files, or it could not tell in time (`apps/desktop/guest/agy/modes.py`).
pub const UNGUARDED: i64 = -32099;
pub const UNSURE: i64 = -32098;

fn piece(kind: &str, words: &str) -> Value {
    json!({ "sessionUpdate": kind, "content": { "type": "text", "text": words } })
}

/// `words` as a conversation's past has them, a command apart from what stands around it, and the
/// commands among them.
fn pieces_of(words: &str) -> (Vec<String>, Vec<&'static str>) {
    let mut pieces = vec![String::new()];
    let mut commands = Vec::new();
    for part in words.split_inclusive(char::is_whitespace) {
        let word = part.trim_end();
        if let Some(command) = COMMANDS.into_iter().find(|command| *command == word) {
            commands.push(command);
            pieces.push(word.to_owned());
            pieces.push(part[word.len()..].to_owned());
        } else {
            pieces.last_mut().expect("a piece").push_str(part);
        }
    }
    pieces.retain(|piece| !piece.is_empty());
    (pieces, commands)
}

impl Program {
    /// The model is at work, or a tool it waits for.
    pub fn is_running(&self) -> bool {
        self.turn.as_ref().is_some_and(|turn| !turn.is_resting)
    }

    /// Every message has its answer.
    pub fn is_at_rest(&self) -> bool {
        self.turn.is_none()
    }

    /// How many commands go on without the model.
    pub fn behind(&self) -> usize {
        self.behind.len()
    }

    /// How many subagents are at work.
    pub fn helpers(&self) -> usize {
        self.helpers.len()
    }

    /// The name of the subagent whose request the card `card` shows.
    pub fn asker(&self, card: &str) -> Option<&str> {
        let is_its = |helper: &&Helper| {
            let request = helper.call.as_ref().and_then(|call| call.request.as_ref());
            request.is_some_and(|request| card.ends_with(&format!("-{request}")))
        };
        let helper = self.helpers.iter().find(is_its)?;
        Some(&helper.name)
    }

    /// The call of the subagent at `at`: whether it waits for the person's word.
    pub fn helper_call(&self, at: usize) -> Option<bool> {
        let call = self.helpers[at].call.as_ref()?;
        Some(call.request.is_some())
    }

    pub fn behind_calls(&self) -> Vec<String> {
        let calls = self.behind.iter().map(|behind| behind.call.id.clone());
        calls.collect()
    }

    /// Nobody hears when the turn that runs is over: every message was answered before it.
    pub fn is_unasked(&self) -> bool {
        self.turn
            .as_ref()
            .is_some_and(|turn| turn.prompts.is_empty())
    }

    pub fn is_stuck(&self) -> bool {
        self.turn.as_ref().is_some_and(|turn| turn.is_stuck)
    }

    /// A turn was stopped before the model had its last message.
    pub fn has_dropped_unread(&self) -> bool {
        self.has_dropped_unread
    }

    /// A message went into the turn that runs.
    pub fn has_joined(&self) -> bool {
        self.turn.as_ref().is_some_and(|turn| turn.has_joined)
    }

    /// A tool runs, or waits for the person's word.
    pub fn has_call(&self) -> bool {
        self.turn.as_ref().is_some_and(|turn| turn.call.is_some())
    }

    pub fn waits_for_person(&self) -> bool {
        let call = self.turn.as_ref().and_then(|turn| turn.call.as_ref());
        call.is_some_and(|call| call.request.is_some())
    }

    /// The words of the person's messages as the model read them, oldest first.
    pub fn asked(&self) -> Vec<&str> {
        self.asked.iter().map(String::as_str).collect()
    }

    /// The commands it took in the messages, wherever they stood.
    pub fn commands(&self) -> &[&'static str] {
        &self.commands
    }

    /// Of what is to go into a turn that runs, the next `count` do not; from then on all do.
    pub fn turns_down(&mut self, count: u32) {
        self.to_turn_down = count;
    }

    /// How often it would not be set to a mode.
    pub fn refused_modes(&self) -> usize {
        self.refused_modes
    }

    /// The person said something, or had what waits sent.
    pub fn is_agreed(&mut self) {
        self.unagreed.clear();
        self.unplanned.clear();
    }

    /// The words of the messages that were to begin a turn and were turned down for that.
    pub fn refused_to_begin(&self) -> &[String] {
        &self.refused_to_begin
    }

    /// How many of those were as nothing guards a plan for sure.
    pub fn refused_for_sure(&self) -> usize {
        self.refused_for_sure
    }

    /// How many messages were turned down as nothing guarded a plan.
    pub fn refused_plans(&self) -> usize {
        self.refused_plans
    }

    /// `words` were to be planned.
    pub fn is_to_plan(&mut self, words: impl Iterator<Item = String>) {
        self.unplanned.extend(words);
    }

    /// What was to be planned, and went in another mode before the person said so, since this was
    /// asked last.
    pub fn take_sent_unplanned(&mut self) -> Vec<String> {
        std::mem::take(&mut self.sent_unplanned)
    }

    /// How often it would not be set to the mode for plans.
    pub fn never_planned(&self) -> usize {
        self.never_planned
    }

    /// What was to go in another mode, and went before the person said so.
    pub fn sent_unagreed(&self) -> &[String] {
        &self.sent_unagreed
    }

    /// What was turned down that way, without the character that nobody sees.
    pub fn turned_down(&self) -> &[String] {
        &self.turned_down
    }

    /// How many messages it had taken before it turned down each of those.
    pub fn turned_down_at(&self) -> &[usize] {
        &self.turned_down_at
    }

    /// What it tells of the conversation when that is loaded, one update after the other.
    pub fn past(&self) -> &[Value] {
        &self.past
    }

    /// The process is gone, in the midst of whatever it did.
    pub fn dies(&mut self) {
        self.words_are_said();
        let call = self.turn.take().and_then(|turn| turn.call);
        let behind = std::mem::take(&mut self.behind).into_iter();
        self.helpers.clear();
        if let Some(call) = call {
            self.keep_call(&call, "failed", None);
        }
        for Behind { call, .. } in behind {
            self.keep_ended(&call);
        }
    }

    /// Another program goes on with the conversation, and is gone. This one, at rest, has nothing
    /// of it, and is given nothing more. That one has a mode of its own, and takes the commands
    /// the person writes there.
    pub fn is_written_beside(&mut self, words: &str, answer: &str) {
        assert!(self.is_at_rest());
        let is_planning = std::mem::take(&mut self.is_planning);
        let taken = self.commands.len();
        self.keep_asked(Some(words));
        self.commands.truncate(taken);
        self.is_planning = is_planning;
        let mut said = piece("agent_message_chunk", answer);
        said["messageId"] = json!(format!("step-{}", self.step));
        self.past.push(said);
        self.step += 1;
    }

    /// Reads everything it was sent so far, and answers.
    pub fn serve(&mut self, talk: &mut Talk) {
        loop {
            let lines = talk.take_sent();
            if lines.is_empty() {
                return;
            }
            self.is_stopping = false;
            for line in lines {
                self.read(talk, &line);
            }
        }
    }

    /// Reads what opens the conversation, while the message behind that is on its way.
    pub fn opens_first(&mut self, talk: &mut Talk) {
        let is_message = |line: &Value| line["method"] == "session/prompt";
        loop {
            let on_its_way = &talk.sent[talk.taken..];
            if on_its_way.is_empty() || on_its_way.iter().any(is_message) {
                return;
            }
            for line in talk.take_sent() {
                self.read(talk, &line);
            }
        }
    }

    /// Reads what opens the conversation, and leaves a message unread.
    pub fn opens(&mut self, talk: &mut Talk) {
        loop {
            let lines = talk.take_sent();
            if lines.is_empty() || lines.iter().any(|line| line["method"] == "session/prompt") {
                return;
            }
            for line in lines {
                self.read(talk, &line);
            }
        }
    }

    fn read(&mut self, talk: &mut Talk, line: &Value) {
        let id = &line["id"];
        let Some(method) = line["method"].as_str() else {
            self.is_told(talk, line);
            return;
        };
        match method {
            "session/set_mode" if self.refuses_modes && talk.engine.is_open() => {
                self.refused_modes += 1;
                self.never_planned += usize::from(line["params"]["modeId"] == "plan");
                let waits = talk.viewer.queue.iter().map(|entry| entry.text.clone());
                self.unagreed.extend(waits);
                talk.refuse(id, REFUSED, "not now");
            }
            "session/set_mode" => {
                self.is_planning = line["params"]["modeId"] == "plan";
                talk.answer(id, json!({}));
            }
            "initialize" => talk.answer(id, json!({ "protocolVersion": 1 })),
            "session/new" => {
                self.session = Some(super::SESSION.to_owned());
                self.is_planning = false;
                talk.answer(id, opened(super::SESSION));
                lists_commands(talk);
            }
            LOOKS => talk.answer(id, json!({ "isOn": talk.is_guarded })),
            "session/fork" => talk.answer(id, opened(super::SESSION)),
            "session/load" => self.load(talk, line),
            "session/prompt" => self.prompt(talk, line),
            "session/cancel" => self.cancel(talk),
            _ => talk.answer(id, json!({})),
        }
    }

    fn load(&mut self, talk: &mut Talk, line: &Value) {
        let asked = line["params"]["sessionId"].as_str();
        // One in which nothing was ever said is not kept; a picture alone is told as nothing.
        if self.session.as_deref() != asked || self.step == 0 {
            talk.refuse(&line["id"], -32002, "Resource not found");
            return;
        }
        for update in self.past.clone() {
            talk.update(update);
        }
        self.is_planning = false;
        talk.answer(&line["id"], opened(asked.expect("a name")));
        lists_commands(talk);
    }

    fn prompt(&mut self, talk: &mut Talk, line: &Value) {
        let blocks = line["params"]["prompt"].as_array().expect("blocks");
        let words = blocks.iter().find_map(|block| block["text"].as_str());
        if let Some(code) = self.unguarded.filter(|_| self.is_planning) {
            self.refused_plans += 1;
            assert!(self.refused_plans < 1_000, "it is asked for ever");
            let words = words.unwrap_or_default().replace('\u{200b}', "");
            if talk.begins(&line["id"]) {
                self.refused_to_begin.push(words.clone());
                self.refused_for_sure += usize::from(code == UNGUARDED);
            }
            talk.refuse(&line["id"], code, "not guarded");
            let waits = talk.viewer.queue.iter().map(|entry| entry.text.clone());
            let waits: Vec<String> = waits.collect();
            let own = words.split("\n\n").filter(|part| !part.is_empty());
            let (own, not_sent): (Vec<String>, Vec<String>) = own
                .map(str::to_owned)
                .partition(|part| waits.contains(part));
            self.is_to_plan(own.into_iter());
            self.not_sent.extend(not_sent);
            if talk.engine.has_plan_given_way() {
                self.is_to_plan(waits.into_iter());
            }
            return;
        }
        let picture = blocks.iter().position(|block| block["type"] == "image");
        if let Some(at) = picture.filter(|_| self.refuses_pictures) {
            let why = format!("Invalid prompt: prompt[{at}]: image: unknown format");
            talk.refuse(&line["id"], NOT_A_PICTURE, &why);
            return;
        }
        let is_for_turn = self.turn.is_some() && !talk.begins(&line["id"]);
        if is_for_turn && self.to_turn_down > 0 {
            self.to_turn_down -= 1;
            let words = words.unwrap_or_default().replace('\u{200b}', "");
            // It is told so once a turn, and at most once more where the person wants it.
            assert!(self.turned_down.len() < 1_000, "it is asked for ever");
            self.turned_down.push(words);
            self.turned_down_at.push(self.asked.len());
            talk.refuse(&line["id"], NOT_INTO_TURN, "not into this turn");
            return;
        }
        let mut helpers = self
            .helpers
            .iter()
            .filter_map(|helper| helper.call.as_ref());
        let is_asking = helpers.any(|call| call.request.is_some());
        let why = match (self.is_stopping, self.waits_for_person() || is_asking) {
            (true, _) => Some("being cancelled; wait for it to finish"),
            (false, true) => Some("waiting for a permission"),
            (false, false) => None,
        };
        if let Some(why) = why {
            let why = format!("Can't add this prompt to session x: the running prompt is {why}");
            talk.refuse(&line["id"], REFUSED, &why);
            return;
        }
        if let Some(turn) = self.turn.as_mut().filter(|turn| turn.is_stuck) {
            turn.prompts.push_back(line["id"].clone());
            self.keep_asked(words);
            return;
        }
        if self.turn.is_some() {
            self.words_are_said();
            let turn = self.turn.as_mut().expect("a turn");
            let first = turn.prompts.pop_front();
            turn.prompts.push_back(line["id"].clone());
            turn.has_joined = !std::mem::take(&mut turn.is_resting);
            turn.has_unread = true;
            let used = std::mem::take(&mut turn.used);
            if let Some(first) = first {
                talk.answer(&first, ended(used));
            }
        } else {
            self.turn = Some(Turn {
                prompts: [line["id"].clone()].into(),
                has_unread: true,
                ..Turn::default()
            });
        }
        self.keep_asked(words);
    }

    fn keep_asked(&mut self, words: Option<&str>) {
        self.step += 1;
        self.turn_from = self.past.len();
        let first = words.and_then(|words| words.split_whitespace().next());
        let is_command = first.is_some_and(|first| COMMANDS.contains(&first));
        let mode = if self.is_planning && !is_command {
            "/plan "
        } else {
            ""
        };
        let told = format!("{mode}{}", words.unwrap_or_default());
        let (pieces, mut commands) = pieces_of(told.trim_end());
        let pieces = pieces
            .iter()
            .map(|words| piece("user_message_chunk", words));
        self.past.extend(pieces);
        if !mode.is_empty() {
            commands.remove(0);
        }
        self.commands.extend(commands);
        if let Some(words) = words {
            let words = words.replace('\u{200b}', "");
            let parts = words.split("\n\n");
            let unagreed = parts.filter(|part| self.unagreed.contains(*part));
            self.sent_unagreed.extend(unagreed.map(str::to_owned));
            if !self.is_planning {
                let parts = words.split("\n\n");
                let unplanned = parts.filter(|part| self.unplanned.contains(*part));
                self.sent_unplanned.extend(unplanned.map(str::to_owned));
            }
            self.asked.push(words);
        }
    }

    /// A step that is stopped has its number, and is told of no more.
    fn step_is_stopped(&mut self) {
        if let Some(turn) = self.turn.as_mut().filter(|turn| !turn.words.is_empty()) {
            turn.words.clear();
            self.step += 1;
        }
    }

    /// Nobody listens any more: it stops what it does, and ends.
    pub fn is_stopped(&mut self) {
        self.step_is_stopped();
        self.dies();
    }

    fn cancel(&mut self, talk: &mut Talk) {
        self.step_is_stopped();
        for Behind { call, .. } in std::mem::take(&mut self.behind) {
            let mut told = self.keep_ended(&call);
            told["sessionUpdate"] = json!("tool_call_update");
            talk.update(told);
        }
        self.end_helpers(talk);
        let Some(turn) = self.turn.take() else {
            return;
        };
        self.is_stopping = !turn.prompts.is_empty();
        // It stays in what it keeps, and goes there once more when it is sent again.
        self.has_dropped_unread |= turn.has_unread;
        if let Some(call) = turn.call {
            self.keep_call(&call, "failed", None);
            talk.call(&call.id, name(&call), &args(&call), "failed");
        }
        for prompt in turn.prompts {
            talk.answer(&prompt, json!({ "stopReason": "cancelled" }));
        }
    }

    /// The person's word on a call.
    fn is_told(&mut self, talk: &mut Talk, line: &Value) {
        let is_its = |helper: &Helper| {
            let request = helper.call.as_ref().and_then(|call| call.request.as_ref());
            request.is_some_and(|request| line["id"] == request.as_str())
        };
        if let Some(at) = self.helpers.iter().position(is_its) {
            self.helper_is_told(talk, at, line);
            return;
        }
        let Some(turn) = &mut self.turn else { return };
        let is_asked = |call: &&mut Call| {
            let request = call.request.as_deref();
            request.is_some_and(|request| line["id"] == request)
        };
        let Some(call) = turn.call.as_mut().filter(is_asked) else {
            return;
        };
        call.request = None;
        if !call.questions.is_empty() {
            let call = turn.call.take().expect("a call");
            self.is_answered(talk, &call, &line["result"]);
            return;
        }
        if line["result"]["outcome"]["optionId"] == "allow" {
            let args = args(call);
            talk.call(&call.id.clone(), "run_command", &args, "in_progress");
            return;
        }
        let call = turn.call.take().expect("a call");
        let why = "permission check failed for command: user denied permission to run command";
        self.keep_call(&call, "failed", Some(why));
        let mut told = told(&call.id, "run_command", &args(&call), "failed");
        told["content"] =
            json!([{ "type": "content", "content": { "type": "text", "text": why } }]);
        talk.update(told);
        self.count(talk);
        self.ends(talk);
    }

    /// One that is refused something is over, and the model hears nothing of it.
    fn helper_is_told(&mut self, talk: &mut Talk, at: usize, line: &Value) {
        let helper = &mut self.helpers[at];
        let call = helper.call.as_mut().expect("a call");
        call.request = None;
        talk.call(&call.id, "run_command", &args(call), "in_progress");
        if line["result"]["outcome"]["optionId"] == "allow" {
            return;
        }
        let call = self.helpers.remove(at).call.expect("a call");
        let why = "permission check failed for command: user denied permission to run command";
        let mut told = told(&call.id, "run_command", &args(&call), "failed");
        told["content"] =
            json!([{ "type": "content", "content": { "type": "text", "text": why } }]);
        talk.update(told);
        self.rest_is_over(talk);
    }

    /// The model said all it had to, and nothing goes on that it is told of.
    fn rest_is_over(&mut self, talk: &mut Talk) {
        let is_resting = self.turn.as_ref().is_some_and(|turn| turn.is_resting);
        if is_resting && !self.is_held() {
            self.answers(talk);
        }
    }

    fn end_helpers(&mut self, talk: &mut Talk) {
        for helper in std::mem::take(&mut self.helpers) {
            if let Some(call) = helper.call {
                talk.call(&call.id, "run_command", &args(&call), "failed");
            }
        }
    }

    fn keep_call(&mut self, call: &Call, status: &str, output: Option<&str>) {
        let mut told = told(&call.id, name(call), &args(call), status);
        told["sessionUpdate"] = json!("tool_call");
        if let Some(output) = output.filter(|_| status == "completed") {
            told["rawOutput"] = json!({ "output": output, "exit_code": 0 });
        } else if let Some(output) = output {
            let words = json!({ "type": "text", "text": output });
            told["content"] = json!([{ "type": "content", "content": words }]);
        }
        self.past[call.at] = told;
    }

    /// A command that went on behind was ended with all the rest.
    fn keep_ended(&mut self, call: &Call) -> Value {
        let words = "Command was terminated by signal or canceled.\n\nNo output from the command.";
        let told = &mut self.past[call.at];
        told["status"] = json!("failed");
        told["rawOutput"] = json!({ "output": words, "exit_code": -1 });
        told.clone()
    }

    /// The model said or did something, or its request failed.
    fn model_acts(&mut self) -> &mut Turn {
        let turn = self.turn.as_mut().expect("a turn");
        assert!(!turn.is_resting, "nothing called on it");
        turn.has_unread = false;
        turn
    }

    /// The step that is being said is over.
    fn words_are_said(&mut self) {
        let Some(turn) = &mut self.turn else { return };
        let words = std::mem::take(&mut turn.words);
        if !words.is_empty() {
            let mut said = piece("agent_message_chunk", &words);
            said["messageId"] = json!(format!("step-{}", self.step));
            self.past.push(said);
            self.step += 1;
        }
    }

    pub fn says(&mut self, talk: &mut Talk, words: &str) {
        self.model_acts().words.push_str(words);
        talk.says(self.step, words);
    }

    /// Something is being said.
    pub fn is_speaking(&self) -> bool {
        self.turn
            .as_ref()
            .is_some_and(|turn| !turn.words.is_empty())
    }

    /// The service's count behind what was said.
    pub fn count(&mut self, talk: &mut Talk) {
        self.words_are_said();
        let size = 100 + self.past.len();
        let turn = self.turn.as_mut().expect("a turn");
        turn.used.asked += size;
        turn.used.given += 10;
        // Where the model was woken it has no message to count for.
        let is_named = !turn.prompts.is_empty();
        talk.counts_as(size, is_named.then(|| turn.used.told()));
    }

    /// Runs a command, which the person may be asked about first.
    pub fn calls(&mut self, talk: &mut Talk, command: &str, is_asking: bool) {
        if self.model_acts().words.is_empty() {
            self.step += 1;
        }
        self.count(talk);
        self.calls += 1;
        let mut call = Call {
            id: format!("call-{}", self.calls),
            command: command.to_owned(),
            questions: Vec::new(),
            request: None,
            at: self.past.len(),
        };
        self.step += 1;
        self.past.push(Value::Null);
        self.keep_call(&call, "in_progress", None);
        talk.call(&call.id, "run_command", &args(&call), "in_progress");
        if is_asking {
            self.requests += 1;
            let request = format!("ask-{}", self.requests);
            talk.asks(&request, &call.id, command);
            call.request = Some(request);
        }
        self.turn.as_mut().expect("a turn").call = Some(call);
    }

    /// The model asks the person `count` questions at once, and does nothing until it hears.
    pub fn asks(&mut self, talk: &mut Talk, count: usize) {
        if self.model_acts().words.is_empty() {
            self.step += 1;
        }
        self.count(talk);
        self.calls += 1;
        self.requests += 1;
        let request = format!("ask-{}", self.requests);
        let call = Call {
            id: format!("call-{}", self.calls),
            command: String::new(),
            questions: (0..count).map(|number| 2 + number % 3).collect(),
            request: Some(request.clone()),
            at: self.past.len(),
        };
        self.step += 1;
        self.past.push(Value::Null);
        self.keep_call(&call, "in_progress", None);
        talk.call(&call.id, ASKS, &args(&call), "in_progress");
        talk.asks_questions(&request, &call.id, &call.questions);
        self.turn.as_mut().expect("a turn").call = Some(call);
    }

    /// The person's answers, or that there are none.
    fn is_answered(&mut self, talk: &mut Talk, call: &Call, result: &Value) {
        let nothing = serde_json::Map::new();
        let content = result["content"].as_object().unwrap_or(&nothing);
        let has_content = !content.is_empty();
        assert_eq!(has_content, result["action"] == "accept", "{result}");
        for (field, given) in content {
            let number = field.trim_start_matches('q').trim_end_matches("_other");
            let number: usize = number.parse().expect("a question's number");
            let options = call.questions[number - 1];
            if field.ends_with("_other") {
                assert!(given.as_str().is_some_and(|words| !words.is_empty()));
                continue;
            }
            let is_multi = number.is_multiple_of(2);
            assert_eq!(given.is_array(), is_multi, "{field}: {given}");
            let given = given.as_array().cloned().unwrap_or(vec![given.clone()]);
            assert!(!given.is_empty(), "{field}");
            for value in given {
                let value: usize = value.as_str().expect("a value").parse().expect("a number");
                assert!((1..=options).contains(&value), "{field}: {value}");
            }
        }
        self.keep_call(call, "completed", None);
        talk.call(&call.id, ASKS, &args(call), "completed");
    }

    /// A call of the model's that is over at once.
    fn calls_quickly(&mut self, talk: &mut Talk, name: &str, args: &Value) {
        if self.model_acts().words.is_empty() {
            self.step += 1;
        }
        self.count(talk);
        self.calls += 1;
        self.step += 1;
        let id = format!("call-{}", self.calls);
        talk.call(&id, name, args, "in_progress");
        self.past.push(told(&id, name, args, "completed"));
        self.past.last_mut().expect("a call")["sessionUpdate"] = json!("tool_call");
        talk.call(&id, name, args, "completed");
    }

    /// The model sends a subagent off.
    pub fn sends_off(&mut self, talk: &mut Talk, name: &str) {
        let args = json!({ "Role": name, "TypeName": "self", "Prompt": "Do it." });
        self.calls_quickly(talk, SENDS_OFF, &args);
        self.adds_helper(name.to_owned(), false);
    }

    /// The subagent at `at` sends one off: nobody hears of that.
    pub fn helper_sends_off(&mut self, at: usize) {
        self.adds_helper(self.helpers[at].name.clone(), true);
    }

    fn adds_helper(&mut self, name: String, is_others: bool) {
        self.sent_off += 1;
        self.helpers.push(Helper {
            id: format!("sub-{}", self.sent_off),
            name,
            is_others,
            call: None,
        });
    }

    /// The model ends all subagents.
    pub fn ends_all(&mut self, talk: &mut Talk) {
        self.calls_quickly(talk, MANAGES, &json!({ "Action": "kill_all" }));
        self.end_helpers(talk);
    }

    /// The model ends the one at `at`.
    pub fn ends_one(&mut self, talk: &mut Talk, at: usize) {
        let id = self.helpers[at].id.clone();
        let args = json!({ "Action": "kill", "ConversationIds": [id] });
        self.calls_quickly(talk, MANAGES, &args);
        if let Some(call) = self.helpers.remove(at).call {
            talk.call(&call.id, "run_command", &self::args(&call), "failed");
        }
    }

    /// The subagent at `at` runs a command, which the person may be asked about first.
    pub fn helper_calls(&mut self, talk: &mut Talk, at: usize, command: &str, is_asking: bool) {
        self.calls += 1;
        let helper = &mut self.helpers[at];
        let mut call = Call {
            id: format!("{}:call-{}", helper.id, self.calls),
            command: command.to_owned(),
            questions: Vec::new(),
            request: None,
            at: 0,
        };
        talk.call(&call.id, "run_command", &args(&call), "pending");
        if is_asking {
            self.requests += 1;
            let request = format!("ask-{}", self.requests);
            talk.asks(&request, &call.id, command);
            call.request = Some(request);
        } else {
            talk.call(&call.id, "run_command", &args(&call), "in_progress");
        }
        helper.call = Some(call);
    }

    /// The command of the subagent at `at` is done.
    pub fn helper_call_is_done(&mut self, talk: &mut Talk, at: usize) {
        let call = self.helpers[at].call.take().expect("a call");
        talk.ran(&call.id, &call.command, "fine");
    }

    /// The subagent at `at` is done, and the model is told where it does nothing else.
    pub fn helper_is_done(&mut self, talk: &mut Talk, at: usize) {
        let helper = self.helpers.remove(at);
        assert!(helper.call.is_none(), "it is at work");
        if helper.is_others {
            self.rest_is_over(talk);
        } else {
            self.is_woken();
        }
    }

    /// The same, of a conversation that is driven by hand.
    pub fn plans_in(mut self, talk: &mut Talk, words: &str) {
        self.turn = Some(Turn::default());
        self.plans(talk, words);
    }

    /// The model writes a plan down that the person is to look at.
    pub fn plans(&mut self, talk: &mut Talk, words: &str) {
        if self.model_acts().words.is_empty() {
            self.step += 1;
        }
        self.count(talk);
        self.calls += 1;
        self.step += 1;
        let id = format!("call-{}", self.calls);
        let args = json!({
            "Path": PLAN_FILE,
            "Content": words,
            "ArtifactMetadata": { "RequestFeedback": true, "UserFacing": true, "Summary": "s" },
        });
        talk.call(&id, WRITES, &args, "in_progress");
        let mut update = told(&id, WRITES, &args, "completed");
        update["content"] = json!([{ "type": "diff", "path": PLAN_FILE, "newText": words }]);
        update["sessionUpdate"] = json!("tool_call");
        self.past.push(update.clone());
        update["sessionUpdate"] = json!("tool_call_update");
        talk.update(update);
    }

    /// The command that runs is done.
    pub fn is_done(&mut self, talk: &mut Talk, printed: &str) {
        let call = self.turn.as_mut().expect("a turn").call.take();
        let call = call.expect("a call");
        let output = format!("Command exited with code 0.\n\nCommand output:\n{printed}\n");
        self.keep_call(&call, "completed", Some(&output));
        talk.ran(&call.id, &call.command, printed);
    }

    /// The model calls a tool of a server's, which runs until [`Self::tool_is_done`].
    pub fn calls_tool(&mut self, talk: &mut Talk, args: &Value) {
        if self.model_acts().words.is_empty() {
            self.step += 1;
        }
        self.count(talk);
        self.calls += 1;
        self.step += 1;
        let id = format!("call-{}", self.calls);
        talk.call(&id, TOOL, args, "in_progress");
        let mut told = told(&id, TOOL, args, "failed");
        told["sessionUpdate"] = json!("tool_call");
        self.past.push(told);
    }

    /// The tool that was called last is done, with what the server said.
    pub fn tool_is_done(&mut self, talk: &mut Talk, words: &str) {
        let told = self.past.last_mut().expect("a call");
        told["status"] = json!("completed");
        told["rawOutput"] = json!(words);
        let mut told = told.clone();
        told["sessionUpdate"] = json!("tool_call_update");
        talk.update(told);
    }

    /// The model goes on without the command that runs.
    pub fn goes_behind(&mut self, is_daemon: bool) {
        let call = self.turn.as_mut().expect("a turn").call.take();
        let call = call.expect("a call");
        assert!(call.request.is_none(), "it waits for the person");
        self.behind.push(Behind { call, is_daemon });
    }

    /// One of those that go on is done, and the model is told where it does nothing else.
    pub fn behind_is_done(&mut self, talk: &mut Talk, at: usize, printed: &str) {
        let Behind { call, .. } = self.behind.remove(at);
        let output =
            format!("Duration: 5s\nCommand exited with code 0.\n\nCommand output:\n{printed}\n");
        self.keep_call(&call, "completed", Some(&output));
        talk.ran(&call.id, &call.command, printed);
        self.is_woken();
    }

    /// The model is called on again, and nothing says why: a job for every hour, say.
    pub fn is_woken(&mut self) {
        let turn = self.turn.get_or_insert_default();
        turn.is_resting = false;
        // It read that long ago.
        turn.has_joined = false;
    }

    /// A tool of the turn that just ended is told once more.
    pub fn says_late(&mut self, talk: &mut Talk) {
        let mut last = self.past[self.turn_from..].iter().rev();
        let call = last.find(|update| update["sessionUpdate"] == "tool_call");
        if let Some(call) = call.cloned() {
            let mut told = call;
            told["sessionUpdate"] = json!("tool_call_update");
            talk.update(told);
        }
    }

    /// The turn is over with what was said. While a command goes on behind, nobody hears of it.
    pub fn ends(&mut self, talk: &mut Talk) {
        self.words_are_said();
        if self.is_held() {
            self.turn.as_mut().expect("a turn").is_resting = true;
        } else {
            self.answers(talk);
        }
    }

    /// Something goes on that the model is told the end of: its message has no answer yet.
    fn is_held(&self) -> bool {
        let mut behind = self.behind.iter();
        behind.any(|behind| !behind.is_daemon) || !self.helpers.is_empty()
    }

    fn answers(&mut self, talk: &mut Talk) {
        let mut turn = self.turn.take().expect("a turn");
        if let Some(prompt) = turn.prompts.pop_front() {
            talk.answer(&prompt, ended(turn.used));
        }
    }

    /// The model's request failed. With a message behind it, that is never answered. An error with
    /// a sign of its own is said without the mark.
    pub fn fails(&mut self, talk: &mut Talk, error: &str, is_stuck: bool) {
        self.model_acts();
        self.words_are_said();
        let words = if error.starts_with('⚠') {
            format!("\n{error}\n")
        } else {
            format!("{MARK}{error}\n")
        };
        let mut said = piece("agent_message_chunk", &words);
        said["messageId"] = json!(format!("step-{}", self.step));
        self.past.push(said);
        talk.says(self.step, &words);
        self.step += 1;
        if is_stuck {
            self.turn.as_mut().expect("a turn").is_stuck = true;
        } else {
            self.answers(talk);
        }
    }
}

/// Behind the answer, as the official one does.
fn lists_commands(talk: &mut Talk) {
    let commands = COMMANDS.map(|name| json!({ "name": &name[1..], "description": "Does it." }));
    talk.update(json!({
        "sessionUpdate": "available_commands_update",
        "availableCommands": commands,
    }));
}

fn name(call: &Call) -> &'static str {
    if call.questions.is_empty() {
        "run_command"
    } else {
        ASKS
    }
}

fn args(call: &Call) -> Value {
    if call.questions.is_empty() {
        return json!({ "CommandLine": call.command });
    }
    let questions = call.questions.iter().map(|count| {
        let options: Vec<String> = (1..=*count).map(|number| format!("o{number}")).collect();
        json!({ "question": "Which?", "options": options })
    });
    json!({ "questions": questions.collect::<Vec<_>>() })
}

fn ended(used: Used) -> Value {
    let mut answer = json!({ "stopReason": "end_turn" });
    if used.given > 0 {
        answer["usage"] = used.told();
    }
    answer
}
