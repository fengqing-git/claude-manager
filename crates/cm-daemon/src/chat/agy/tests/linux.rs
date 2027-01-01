//! An account's Linux as far as conversations with Antigravity reach into it: the relays that the
//! daemon opens, the keepers those start, which stay when a relay goes (`guest/agy/relay.py`),
//! and their programs.

use std::collections::{HashMap, HashSet, VecDeque};
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::Duration;

use cm_proto::{ChatHostRole, Notice, NoticeCode};
use serde_json::{Value, json};
use tokio::sync::mpsc;
use tokio::time::sleep;
use tokio_util::sync::CancellationToken;

use super::super::program;
use super::agy::{Agy, Pasts, piece, text_of};
use crate::chat_host::fixture;
use crate::chat_host::{Host, Owned};
use crate::runtime::SessionInput;

/// More than any test has a use for.
const MOST_RELAYS: usize = 200;

#[derive(Clone, Default)]
pub(super) struct Linux(Arc<Mutex<World>>);

#[derive(Default)]
struct World {
    next: u32,
    /// By the chat host they are of.
    keepers: HashMap<String, Keeper>,
    pasts: Pasts,
    /// Every `init`, in order.
    inits: Vec<Value>,
    /// Every line a program was given, in order.
    given: Vec<Value>,
    /// The app's words to a keeper itself.
    told: Vec<Value>,
    /// The runs that ended, in order.
    ended: Vec<String>,
    /// What the next programs come to instead: the keeper's word for it.
    refusals: VecDeque<Value>,
    /// Neither a stop nor an end is heard.
    is_deaf: bool,
    /// How many of the relays that are to end a program break off before they did.
    cut_ends: usize,
    /// The conversations another program wrote in while the keeper knew that nothing is done.
    written_beside: HashSet<String>,
    /// The conversations a terminal has open.
    in_terminal: HashSet<String>,
    ways: Vec<Way>,
}

/// A relay that runs.
#[derive(Clone)]
struct Way {
    host: Arc<Host>,
    generation: u64,
}

struct Keeper {
    run: String,
    way: Option<Way>,
    /// The program's lines, from the first on.
    lines: Vec<String>,
    /// How many of the app's it took.
    took: u64,
    /// The words every relay is told.
    words: Vec<Value>,
    agy: Option<Agy>,
    /// Nothing is done.
    is_still: bool,
    /// The next line is the first of a turn.
    is_beginning: bool,
    has_strange_words: bool,
}

impl Way {
    fn print(&self, lines: &[String]) {
        fixture::print_lines(&self.host, self.generation, lines);
    }

    fn say(&self, word: &Value) {
        self.print(&[word.to_string()]);
    }

    fn end(&self) {
        let bridge = self.host.tap.subscribe().borrow().bridge;
        let is_there =
            bridge.is_some_and(|role| role.generation == self.generation && !role.state.is_over());
        if is_there {
            fixture::end_bridge(&self.host, self.generation, None);
        }
    }

    fn says_that_linux_stops(&self) {
        let notice = Notice::new(NoticeCode::InstanceStopping, Some(self.host.instance));
        self.host
            .notice(ChatHostRole::Bridge, self.generation, notice);
    }

    fn is(&self, other: &Self) -> bool {
        Arc::ptr_eq(&self.host, &other.host) && self.generation == other.generation
    }
}

impl Keeper {
    fn tell(&self, word: &Value) {
        if let Some(way) = &self.way {
            way.say(word);
        }
    }

    fn print(&mut self, lines: Vec<Value>) {
        let from = self.lines.len();
        self.lines.extend(lines.iter().map(Value::to_string));
        self.give_from(from);
    }

    fn give_from(&self, from: usize) {
        let Some(way) = &self.way else { return };
        let lines = self.lines.iter().enumerate().skip(from);
        let lines: Vec<String> = lines
            .map(|(at, line)| format!("{} {line}", at + 1))
            .collect();
        if !lines.is_empty() {
            way.print(&lines);
        }
    }

    fn joins(&mut self, way: &Way, read: u64) {
        way.say(&json!({ "type": "joined", "run": self.run, "took": self.took, "protocol": 1 }));
        self.way = Some(way.clone());
        for word in &self.words {
            way.say(word);
        }
        self.give_from(usize::try_from(read).unwrap());
    }

    fn exits(&mut self, code: i64, said: Option<&str>) {
        self.agy = None;
        let exited = json!({ "type": "exited", "code": code, "said": said });
        self.tell(&exited);
        self.words.push(exited);
    }
}

impl World {
    fn name(&mut self) -> String {
        self.next += 1;
        format!("{:08x}-0000-4000-8000-000000000000", self.next)
    }

    fn end(&mut self, chat: &str) {
        if let Some(keeper) = self.keepers.remove(chat) {
            keeper.tell(&json!({ "type": "ended" }));
            self.ended.push(keeper.run);
            if let Some(way) = keeper.way {
                way.end();
            }
        }
    }

    fn begin(&mut self, chat: &str, init: &Value, way: &Way) {
        // A conversation is only ever open once.
        let session = init["session"].as_str();
        let same = self
            .inits
            .iter()
            .filter(|one| session.is_some() && one["session"].as_str() == session);
        let same: HashSet<String> = same
            .filter_map(|one| Some(one["chat"].as_str()?.to_owned()))
            .collect();
        for other in same.iter().map(String::as_str).chain([chat]) {
            self.end(other);
        }
        if let Some(session) = session {
            self.written_beside.remove(session);
        }
        self.next += 1;
        let run = format!("run-{}", self.next);
        let mut words = Vec::new();
        if let Some(name) = init["worktree"]["name"]
            .as_str()
            .or_else(|| init["worktree"].is_object().then_some("quiet-fox"))
        {
            let folder = init["cwd"].as_str().unwrap();
            words.push(json!({
                "type": "worktree_opened", "path": format!("{folder}/.claude/worktrees/{name}"),
                "name": name, "change": "created", "branch": format!("worktree-{name}"),
            }));
        }
        let refusal = self.refusals.pop_front();
        let is_there = refusal.is_none();
        words.push(refusal.unwrap_or_else(|| json!({ "type": "started" })));
        let mut keeper = Keeper {
            run,
            way: None,
            lines: Vec::new(),
            took: 0,
            words,
            agy: is_there.then(Agy::default),
            is_still: false,
            is_beginning: false,
            has_strange_words: false,
        };
        keeper.joins(way, 0);
        self.keepers.insert(chat.to_owned(), keeper);
    }

    fn greeted(&mut self, init: &Value, way: &Way) -> Role {
        assert_eq!(init["type"], "init");
        // No time passes meanwhile, and so nobody's patience ends.
        let is_endless = self.inits.len() >= MOST_RELAYS;
        assert!(
            !is_endless,
            "one relay is opened behind the other, without end"
        );
        self.inits.push(init.clone());
        let (chat, run) = (init["chat"].as_str().unwrap(), init["run"].as_str());
        // Some of it the relay finds out itself, and begins no keeper.
        let is_relays =
            |word: &mut Value| word["reason"] == "not_trusted" || word["reason"] == "settings";
        if init["wants"] == "new"
            && let Some(refusal) = self.refusals.pop_front_if(is_relays)
        {
            if self.keepers.contains_key(chat) {
                self.end(chat);
            }
            way.say(&refusal);
            return Role::Through;
        }
        let keeper = self.keepers.get_mut(chat);
        let keeper = keeper.filter(|keeper| run.is_none_or(|run| keeper.run == run));
        match (init["wants"].as_str().unwrap(), keeper) {
            ("new", _) => self.begin(chat, init, way),
            ("join", Some(keeper)) => keeper.joins(way, init["read"].as_u64().unwrap()),
            ("join", None) => {
                way.say(&json!({ "type": "gone" }));
                return Role::Through;
            }
            ("end", _) if self.cut_ends > 0 => {
                self.cut_ends -= 1;
                return Role::Through;
            }
            ("end", keeper) => {
                if keeper.is_some() {
                    self.end(chat);
                }
                way.say(&json!({ "type": "ended" }));
                return Role::Through;
            }
            ("ask", _) => {
                way.say(&json!({ "type": "ready" }));
                return Role::Answers;
            }
            (other, _) => panic!("no relay is there for that: {other}"),
        }
        Role::Keeper(chat.to_owned())
    }

    /// A line for the program or its keeper.
    fn hear(&mut self, chat: &str, way: &Way, line: &str) {
        let Some(keeper) = self.keepers.get_mut(chat) else {
            return;
        };
        if !keeper.way.as_ref().is_some_and(|own| own.is(way)) {
            return;
        }
        if line.starts_with('{') {
            let word: Value = serde_json::from_str(line).unwrap();
            self.told.push(word.clone());
            if word["type"] == "end" && !self.is_deaf {
                self.end(chat);
            } else if word["type"] == "still" {
                keeper.is_still = true;
            } else if word["type"] == "turn" {
                keeper.is_beginning = word["begins"] == true;
            } else if word.get("requestId").is_some() {
                way.say(&answer(&word));
            }
            return;
        }
        let (number, line) = line.split_once(' ').unwrap();
        let number: u64 = number
            .parse()
            .expect("no test says as much as goes in pieces");
        if number <= keeper.took || keeper.has_strange_words {
            return;
        }
        let session = keeper.agy.as_ref().map(Agy::session);
        let is_one_of =
            |all: &HashSet<String>| session.is_some_and(|session| all.contains(session));
        if (keeper.is_still && is_one_of(&self.written_beside))
            || (keeper.is_beginning && is_one_of(&self.in_terminal))
        {
            keeper.has_strange_words = true;
            way.say(&json!({ "type": "stale" }));
            return;
        }
        keeper.is_still = false;
        keeper.is_beginning = false;
        assert_eq!(number, keeper.took + 1, "a line never came");
        keeper.took = number;
        way.say(&json!({ "type": "took", "n": number }));
        let line: Value = serde_json::from_str(line).unwrap();
        self.given.push(line.clone());
        if self.is_deaf && line["method"] == "session/cancel" {
            return;
        }
        let next = self.name();
        let (keeper, pasts) = (self.keepers.get_mut(chat).unwrap(), &mut self.pasts);
        let Some(agy) = &mut keeper.agy else { return };
        let said = agy.hear(&line, pasts, &next);
        keeper.print(said.lines);
        if said.has_crashed {
            keeper.exits(-9, None);
        }
    }
}

/// What a keeper answers a question of the service.
fn answer(asked: &Value) -> Value {
    let id = &asked["requestId"];
    match asked["type"].as_str().unwrap() {
        "list_files" => {
            json!({ "type": "files", "requestId": id, "entries": [], "isPartial": false })
        }
        "worktree_release" => json!({ "type": "worktree_failed", "requestId": id }),
        other => panic!("nobody asks for that: {other}"),
    }
}

impl Linux {
    fn world(&self) -> MutexGuard<'_, World> {
        self.0.lock().unwrap()
    }

    /// A relay the daemon opened, until it ends.
    pub(super) fn serve(
        &self,
        host: &Arc<Host>,
        owned: &Owned,
        inputs: mpsc::Receiver<SessionInput>,
    ) {
        let way = Way {
            host: Arc::clone(host),
            generation: owned.generation,
        };
        self.world().ways.push(way.clone());
        tokio::spawn(relay(self.clone(), way, owned.stop.clone(), inputs));
    }

    /// The way to every keeper breaks; they stay.
    pub(super) fn break_ways(&self) {
        let ways = std::mem::take(&mut self.world().ways);
        for keeper in self.world().keepers.values_mut() {
            keeper.way = None;
        }
        ways.iter().for_each(Way::end);
    }

    /// Every program is killed; its keeper says so.
    pub(super) fn kill(&self) {
        for keeper in self.world().keepers.values_mut() {
            keeper.exits(-9, None);
        }
    }

    /// Every program is told to end by whoever stops Linux, as one is that is stopped.
    pub(super) fn end_programs(&self) {
        let mut world = self.world();
        let World { keepers, pasts, .. } = &mut *world;
        for agy in keepers
            .values_mut()
            .filter_map(|keeper| keeper.agy.as_mut())
        {
            agy.step_is_stopped(pasts);
        }
        drop(world);
        self.kill_keepers();
    }

    /// Every keeper is, and all it had with it.
    pub(super) fn kill_keepers(&self) {
        let keepers = std::mem::take(&mut self.world().keepers);
        for way in keepers.into_values().filter_map(|keeper| keeper.way) {
            way.end();
        }
    }

    /// Linux is about to stop: that is said before anything in it ends.
    pub(super) fn is_stopping(&self) {
        let ways = self.world().ways.clone();
        ways.iter().for_each(Way::says_that_linux_stops);
    }

    /// Linux stops.
    pub(super) fn stop(&self) {
        let (keepers, ways) = {
            let mut world = self.world();
            (
                std::mem::take(&mut world.keepers),
                std::mem::take(&mut world.ways),
            )
        };
        drop(keepers);
        for way in ways {
            way.says_that_linux_stops();
            let code = NoticeCode::InstanceStopping;
            fixture::end_bridge(&way.host, way.generation, Some(code));
        }
    }

    pub(super) fn is_deaf(&self) {
        self.world().is_deaf = true;
    }

    /// So many of the next relays that are to end a program break off before they did.
    pub(super) fn cut_ends(&self, count: usize) {
        self.world().cut_ends = count;
    }

    /// Somebody's own `agy` goes on with `session`, asked for `asked`.
    pub(super) fn write_beside(&self, session: &str, asked: &str, answer: &str) {
        let mut world = self.world();
        let past = world.pasts.entry(session.to_owned()).or_default();
        past.push(piece("user_message_chunk", asked));
        past.push(piece("agent_message_chunk", answer));
        world.written_beside.insert(session.to_owned());
    }

    /// Somebody's own `agy` has just these open in a terminal.
    pub(super) fn have_in_terminal(&self, sessions: &[&str]) {
        self.world().in_terminal = sessions.iter().map(ToString::to_string).collect();
    }

    /// The next program does not start, for which its keeper says `word`.
    pub(super) fn refuse_next(&self, word: Value) {
        self.world().refusals.push_back(word);
    }

    /// `agy` lost all it had.
    pub(super) fn forget(&self) {
        self.world().pasts.clear();
    }

    pub(super) fn inits(&self) -> Vec<Value> {
        self.world().inits.clone()
    }

    /// What each relay was there for.
    pub(super) fn wants(&self) -> Vec<String> {
        let inits = self.inits().into_iter();
        inits
            .map(|init| init["wants"].as_str().unwrap().to_owned())
            .collect()
    }

    pub(super) fn given(&self) -> Vec<Value> {
        self.world().given.clone()
    }

    /// The words of `kind` that keepers were told.
    pub(super) fn told(&self, kind: &str) -> Vec<Value> {
        let told = self.world().told.clone().into_iter();
        told.filter(|word| word["type"] == kind).collect()
    }

    /// The lines of `method` that programs were given.
    pub(super) fn asked(&self, method: &str) -> Vec<Value> {
        let given = self.given().into_iter();
        given.filter(|line| line["method"] == method).collect()
    }

    /// The words of every message, in order.
    pub(super) fn prompts(&self) -> Vec<String> {
        let prompts = self.asked("session/prompt").into_iter();
        prompts
            .map(|line| text_of(&line["params"]["prompt"]))
            .collect()
    }

    pub(super) fn running(&self) -> usize {
        self.world().keepers.len()
    }

    pub(super) fn behind(&self) -> usize {
        let world = self.world();
        let agys = world
            .keepers
            .values()
            .filter_map(|keeper| keeper.agy.as_ref());
        agys.map(Agy::behind).sum()
    }

    pub(super) fn ended(&self) -> Vec<String> {
        self.world().ended.clone()
    }

    pub(super) fn forget_ended(&self) {
        self.world().ended.clear();
    }
}

/// What a relay is there for once it was greeted.
enum Role {
    Keeper(String),
    /// No program runs: it only answers.
    Answers,
    Through,
}

async fn relay(
    linux: Linux,
    way: Way,
    stop: CancellationToken,
    mut inputs: mpsc::Receiver<SessionInput>,
) {
    let mut role = None;
    let mut has_program = false;
    while !matches!(role, Some(Role::Through)) {
        let given = tokio::select! {
            biased;
            () = stop.cancelled() => break,
            given = inputs.recv() => given,
        };
        let bytes = match given {
            Some(SessionInput::Data(bytes)) => bytes,
            Some(SessionInput::Eof) | None => break,
            Some(_) => panic!("a relay is only ever given lines"),
        };
        let text = std::str::from_utf8(&bytes).unwrap();
        let lines = text.strip_suffix('\n').expect("only whole lines go");
        for line in lines.split('\n') {
            if !std::mem::replace(&mut has_program, true) {
                let program: String = serde_json::from_str(line).unwrap();
                assert!(program == program::source(), "its program comes first");
                continue;
            }
            match &role {
                None => {
                    let init: Value = serde_json::from_str(line).unwrap();
                    role = Some(linux.world().greeted(&init, &way));
                }
                Some(Role::Keeper(chat)) => {
                    if line.contains("\"refuse") {
                        // Whoever says more at once has said it by then.
                        sleep(Duration::from_secs(1)).await;
                    }
                    linux.world().hear(chat, &way, line);
                }
                Some(Role::Answers) => way.say(&answer(&serde_json::from_str(line).unwrap())),
                Some(Role::Through) => {}
            }
        }
    }
    let mut world = linux.world();
    for keeper in world.keepers.values_mut() {
        keeper.way.take_if(|own| own.is(&way));
    }
    world.ways.retain(|one| !one.is(&way));
    drop(world);
    way.end();
}
