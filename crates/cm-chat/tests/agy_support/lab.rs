//! A conversation with the made-up `agy`, which reads what it is sent at once.

use cm_chat::agy::{AgyFact, AgyStart};
use cm_chat::conversation::PersonMessages;
use cm_chat_proto::{ChatItem, ItemBody};

use super::{Program, START_MS, Talk, config, line_of};

pub struct Lab {
    pub talk: Talk,
    pub agy: Program,
}

/// What every engine knows of an item: a card is gone with the engine that asked.
fn row(item: &ChatItem) -> Option<String> {
    if matches!(item.body, ItemBody::Card(_)) {
        return None;
    }
    let is_users = matches!(item.body, ItemBody::User { .. } | ItemBody::TurnEnd { .. });
    let when = item.at.as_millisecond() - START_MS;
    let when = if is_users {
        format!(" @{when}")
    } else {
        String::new()
    };
    Some(format!("{}{when} {}", item.id, line_of(item)))
}

impl Lab {
    pub fn new() -> Self {
        Self::of(PersonMessages::AfterTurn)
    }

    pub fn of(person: PersonMessages) -> Self {
        let mut config = config(AgyStart::New);
        config.person = person;
        let lab = Self {
            talk: Talk::new(config),
            agy: Program::default(),
        };
        lab.with(|talk| talk)
    }

    pub fn send(&mut self, words: &str) {
        self.talk.advance(60_000);
        self.talk.send(words).expect("taken");
        self.agy.serve(&mut self.talk);
    }

    pub fn turn(&mut self, words: &str, answer: &str) {
        self.send(words);
        self.reply(answer);
    }

    pub fn reply(&mut self, answer: &str) {
        self.says(answer);
        self.agy.ends(&mut self.talk);
        self.agy.serve(&mut self.talk);
    }

    /// An answer, and the service's count.
    pub fn says(&mut self, answer: &str) {
        self.agy.says(&mut self.talk, answer);
        self.agy.count(&mut self.talk);
    }

    pub fn run(&mut self, command: &str) {
        self.agy.calls(&mut self.talk, command, false);
        self.agy.is_done(&mut self.talk, "fine");
    }

    /// A message that leaves a command running behind it.
    pub fn starts(&mut self, command: &str, is_daemon: bool) {
        self.send("Start it.");
        self.agy.says(&mut self.talk, "I start it.");
        self.agy.calls(&mut self.talk, command, false);
        self.agy.goes_behind(is_daemon);
        self.reply("It runs.");
    }

    /// The app goes, and another one takes the conversation up later.
    pub fn taken_up(mut self) -> Self {
        self.agy.dies();
        self.talk.fact(AgyFact::RelayExited);
        self.talk.advance(3_600_000);
        self.with(Talk::taken_up)
    }

    /// The app is gone without a word to the engine, and another one takes the conversation up.
    pub fn killed(mut self) -> Self {
        self.agy.dies();
        self.with(Talk::taken_up)
    }

    /// Another program for the same engine.
    pub fn reopened(mut self) -> Self {
        self.agy.dies();
        self.talk.take_sent();
        self.with(|talk| talk)
    }

    /// What it was sent since it was at rest was not taken: another program had gone on with the
    /// conversation.
    pub fn is_given_nothing(&mut self) {
        self.talk.take_sent();
        self.agy.dies();
        self.talk.fact(AgyFact::WrittenBeside);
    }

    pub fn with(self, up: impl FnOnce(Talk) -> Talk) -> Self {
        let mut lab = Self {
            talk: up(self.talk),
            agy: self.agy,
        };
        lab.talk.fact(AgyFact::RelayOpened);
        lab.agy.serve(&mut lab.talk);
        lab
    }

    pub fn rows(&mut self) -> Vec<String> {
        self.talk.check();
        self.talk.everything().iter().filter_map(row).collect()
    }
}
