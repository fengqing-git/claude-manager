//! The conversation itself: what it is made of, and the one way in.

mod access;
mod again;
mod asking;
mod beside;
mod cards;
mod commands;
mod desktop;
mod emit;
mod history;
mod lines;
mod link;
mod memory;
mod planning;
mod quiet;
mod restore;
mod send;
mod status;
mod steer;
mod stop;
mod streams;
mod timers;
mod tools;
mod turns;
mod unsure;
mod view;

use std::collections::BTreeSet;
use std::ops::Range;

use cm_chat_proto::desktop::DesktopUsageLimit;
use cm_chat_proto::{
    ChatControls, ChatEndReason, ChatEvent, ChatRef, ChatStatus, ProviderTrouble, QueuedMessage,
    Timestamp,
};
use serde_json::Value;

use super::allowed::Allowed;
use super::controls::Controls;
use super::input::{AgyConfig, AgyInput, AgyStart};
use super::kept::AgySaid;
use super::past::{AgyPast, AgyTurn};
use super::subagents::Subagents;
use super::wire::Usage;
use super::{AgyEffects, AgyNews, AgyRefusal, AgyRequest};
use crate::conversation::items::{Entry as Row, Items};
use crate::conversation::keys::Keys;
use crate::conversation::queue::{Entry, Queue};
use crate::conversation::{Log, PersonMessages};

pub(super) use send::{refer, row_of_message};
pub(super) use streams::row_id;
pub(super) use turns::{end_ids, words_of};

use cards::Cards;
use desktop::Desktop;
use link::Link;
use planning::Plans;
use quiet::Left;
use send::Sent;
use stop::Stopping;
use streams::Stream;
use timers::Timers;
use tools::Tools;
use turns::Turn;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Phase {
    /// No program runs, or it was not spoken to.
    Waiting,
    /// The program was asked to open the conversation.
    Opening,
    Open,
    Ended(ChatEndReason),
}

/// What the log last said of the derived values, which snapshots give as they are.
#[derive(Debug, Clone)]
struct Shown {
    status: ChatStatus,
    controls: ChatControls,
    queue: Vec<QueuedMessage>,
}

#[derive(Debug, Default)]
struct Outbox {
    events: Vec<ChatEvent>,
    requests: Vec<AgyRequest>,
    named: Option<ChatRef>,
    titled: Option<String>,
    said: Vec<AgySaid>,
    past: Option<AgyPast>,
    over: Vec<AgyTurn>,
    news: Vec<AgyNews>,
}

/// What the program is told whenever it opens the conversation.
#[derive(Debug)]
struct Setup {
    cwd: String,
    servers: Vec<Value>,
    /// Their names.
    names: Vec<String>,
    eager_servers: Vec<String>,
    instructions: Option<String>,
    app_version: String,
    is_plugin_off: bool,
    is_off_told: bool,
    /// That nobody could tell, since the person or the model said something.
    is_unsure_told: bool,
    /// The person said that it goes without the plugin, before nobody could tell any more.
    had_word: bool,
}

/// The names of `mcpServers`.
fn names_of(servers: &[Value]) -> Vec<String> {
    let names = servers
        .iter()
        .filter_map(|server| super::wire::text(server, "name"));
    names.map(str::to_owned).collect()
}

#[derive(Debug)]
pub struct AgyConversation {
    chat: ChatRef,
    /// What viewers knew it by before the program named it.
    aliases: Vec<ChatRef>,
    title: String,
    setup: Setup,
    /// How the program is asked for it: by its own id as soon as it has one.
    start: AgyStart,
    person: PersonMessages,
    now: Timestamp,
    phase: Phase,
    refusal: Option<AgyRefusal>,
    /// What of the account's the last turn failed for, or the conversation did not open for.
    trouble: Option<ProviderTrouble>,
    link: Link,
    out: Outbox,
    log: Log,
    /// A run of streamed text not yet numbered: (when, item, text).
    unnumbered: Option<(Timestamp, String, String)>,
    shown: Shown,
    items: Items,
    /// Older turns than memory's items were read of its past.
    has_older: bool,
    /// The `order`s of those that were read of it.
    read_into: Vec<Range<u64>>,
    /// Where a turn that goes on for long is parted, by the `order` of a part's first item.
    parts: BTreeSet<u64>,
    /// The items since the last turn or part of one began.
    part_items: usize,
    /// Items that changed, for the turns they are of.
    touched: BTreeSet<String>,
    next_id: u64,
    /// What is kept of its messages, those of the engines before too.
    said: Vec<AgySaid>,
    /// The number of the message that is sent next.
    next_said: u64,
    /// The messages that went into a turn that ran, by their items' ids.
    joined: BTreeSet<String>,
    /// What a program was given that is gone, and nobody heard an answer to, oldest first.
    handed: Vec<Entry>,
    /// It took none of them, for certain.
    is_refused: bool,
    /// The first of those stand in the conversation as this row, by its id, and are so many.
    again: Option<(String, usize)>,
    /// The person's stop came before they could go again.
    is_stop_wanted: bool,
    turn: Turn,
    stream: Option<Stream>,
    tools: Tools,
    subagents: Subagents,
    cards: Cards,
    plans: Plans,
    allowed: Allowed,
    queue: Queue,
    /// What of it was for the next step and waits for the person, by its ids.
    urgent: Vec<String>,
    /// What waits for the person was to go in a mode that `agy` is not in, or that nothing guards:
    /// with the first of it taken back the rest waits as well.
    is_kept_for_mode: bool,
    /// A turn was stopped for a message of the person's, which goes before what the app itself
    /// says.
    is_held_for_message: bool,
    /// What waited with the engine before, by its ids: whose it was nobody knows any more.
    restored: Vec<String>,
    /// What waits only until it is tried again, by its ids: nobody could tell whether anything
    /// guards a plan.
    unsure: Vec<String>,
    /// What the program was given and did not answer yet, oldest first.
    sent: Vec<Sent>,
    /// Those it has not answered yet though their turns are over here.
    left: Vec<Left>,
    /// One that came while no turn ran.
    early_count: Option<(Usage, Timestamp)>,
    /// Calls that ended when memory had let go of their rows.
    changed_past: Vec<Row>,
    stopping: Option<Stopping>,
    is_closing: bool,
    /// The used-up limit the queue is kept for.
    limit: Option<DesktopUsageLimit>,
    controls: Controls,
    desktop: Desktop,
    keys: Keys,
    desktop_keys: Keys,
    timers: Timers,
}

/// The number in the item's id of a message, as [`AgyConversation::next_said_id`] makes them.
fn number_of(said: &AgySaid) -> Option<u64> {
    said.id.strip_prefix(send::SAID)?.parse().ok()
}

impl AgyConversation {
    /// A conversation whose program is about to start; its first events say how it stands.
    pub fn new(now: Timestamp, config: AgyConfig) -> (Self, AgyEffects) {
        let last_said = config.said.iter().filter_map(number_of).max();
        let mut conversation = Self {
            chat: config.chat,
            aliases: Vec::new(),
            title: config.title,
            setup: Setup {
                names: names_of(&config.servers),
                cwd: config.cwd,
                servers: config.servers,
                eager_servers: config.eager_servers,
                instructions: config.instructions,
                app_version: config.app_version,
                is_plugin_off: false,
                is_off_told: false,
                is_unsure_told: false,
                had_word: false,
            },
            link: Link::new(&config.start),
            start: config.start,
            person: config.person,
            now,
            phase: Phase::Waiting,
            refusal: None,
            trouble: None,
            out: Outbox::default(),
            log: Log::new(config.epoch),
            unnumbered: None,
            shown: Shown {
                status: status::initial(),
                controls: ChatControls::default(),
                queue: Vec::new(),
            },
            items: Items::default(),
            has_older: false,
            read_into: Vec::new(),
            parts: BTreeSet::new(),
            part_items: 0,
            touched: BTreeSet::new(),
            next_id: 1,
            said: config.said,
            next_said: last_said.map_or(1, |last| last.saturating_add(1)),
            joined: BTreeSet::new(),
            handed: Vec::new(),
            is_refused: false,
            again: None,
            is_stop_wanted: false,
            turn: Turn::default(),
            stream: None,
            tools: Tools::default(),
            subagents: Subagents::default(),
            cards: Cards::default(),
            plans: Plans::default(),
            allowed: Allowed::default(),
            queue: Queue::default(),
            urgent: Vec::new(),
            is_kept_for_mode: false,
            is_held_for_message: false,
            restored: Vec::new(),
            unsure: Vec::new(),
            sent: Vec::new(),
            left: Vec::new(),
            early_count: None,
            changed_past: Vec::new(),
            stopping: None,
            is_closing: false,
            limit: None,
            controls: Controls::new(config.mode, config.model, config.effort, config.models),
            desktop: Desktop::default(),
            keys: Keys::default(),
            desktop_keys: Keys::default(),
            timers: Timers::default(),
        };
        conversation.announce();
        let effects = conversation.take_effects();
        (conversation, effects)
    }

    pub fn handle(&mut self, now: Timestamp, input: AgyInput) -> AgyEffects {
        self.now = now;
        let reply = match input {
            AgyInput::Line { line, value } => {
                self.on_line(line, &value);
                None
            }
            AgyInput::Command(command) => Some(self.on_command(command, false)),
            AgyInput::NextStep(command) => Some(self.on_command(command, true)),
            AgyInput::Desktop(command) => Some(self.on_desktop_command(command)),
            AgyInput::SwitchWhenIdle(wanted) => Some(self.want_switch(wanted)),
            AgyInput::Timer(timer) => {
                self.on_timer(timer);
                None
            }
            AgyInput::Fact(fact) => {
                self.on_fact(fact);
                None
            }
            AgyInput::OwnCard(own) => {
                self.on_own_card(own);
                None
            }
        };
        self.settle();
        let mut effects = self.take_effects();
        effects.reply = reply;
        effects
    }

    /// What follows from whatever happened.
    fn settle(&mut self) {
        self.is_all_stopped();
        self.pump();
        self.ask_about_plan();
        self.watch_reach();
        self.watch_quiet();
        self.tell_changed_turns();
        self.refresh();
    }

    /// The program has the conversation open, and may be given a message.
    pub fn is_open(&self) -> bool {
        self.phase == Phase::Open
    }
}
