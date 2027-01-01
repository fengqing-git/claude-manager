//! One day, and what must hold at its end.

mod waits;

use std::collections::{BTreeMap, BTreeSet};

use cm_chat::agy::{AgyFact, AgyStart};
use cm_chat::conversation::PersonMessages;
use cm_chat_proto::{
    CardAsk, ChatImage, ChatItem, ConversationState, ItemBody, PermissionModeId, Question,
};
use pretty_assertions::assert_eq;
use serde_json::json;

use crate::agy_support::{Program, Talk, UNGUARDED, UNSURE, config, image, line_of};
use crate::dice::Dice;

const STEPS: u64 = 70;
/// A program that runs has read what it was sent after so long.
const AT_ONCE_MS: i64 = 1_000;
/// What says yes to a plan.
const YES: &str = "I approve the plan. Implement it.";
const QUOTA: &str = "Error 429, Message: You exceeded your current quota, Status: \
                     RESOURCE_EXHAUSTED, Details: [map[retryDelay:900s]]";
const ERRORS: [&str; 3] = [
    QUOTA,
    "Error 400, Message: bad request, Status: INVALID_ARGUMENT, Details: []",
    "⚠ There was a network issue connecting to the server, please try again.",
];

struct Once {
    words: String,
    is_persons: bool,
    /// The person wanted it told to the model while that works.
    is_urgent: bool,
    /// To which engine.
    engine: usize,
}

pub struct Day {
    talk: Talk,
    agy: Program,
    dice: Dice,
    /// The program runs and can be spoken to.
    is_alive: bool,
    /// What the person said, and how often.
    said: BTreeMap<String, usize>,
    images: Vec<String>,
    /// What the model said, piece by piece.
    replies: Vec<String>,
    count: u64,
    /// Where nobody could know whether a message was heard, it may have gone twice.
    may_repeat: bool,
    /// How often the person said yes to a plan.
    yeses: usize,
    /// What was said once.
    order: Vec<Once>,
    /// What waited for the person at some time.
    kept: BTreeSet<String>,
    engines: usize,
    /// They put a plan away rather than go on from it.
    is_ending: bool,
    /// Now and then `agy` takes no picture and no other mode.
    is_refusing: bool,
    /// The person stopped something and said nothing since, which the app's own wait for.
    has_stopped: bool,
    /// What they said since they did last.
    said_since_stop: Option<Vec<String>>,
    stopped: waits::Stopped,
    /// How often the conversation had said that nothing guards a plan before that was so.
    told_before: usize,
    /// Now and then the plugin that guards a plan is off.
    has_plugin_off: bool,
    is_plugin_on: bool,
    /// The mode the person chose last is the one for plans.
    is_to_plan: bool,
    /// They spoke since nothing guards that.
    has_word: bool,
    /// How often `agy` would not be set to a mode by then, and messages were turned down as
    /// nothing guards a plan.
    refused_since: (usize, usize),
    /// How often `agy` would not plan by the time they chose it.
    never_planned: usize,
    /// What the app itself said could go in another mode a moment ago.
    could_go: bool,
    /// The relay looks whether anything guards a plan, and hands nothing over meanwhile.
    is_looking: bool,
    late: usize,
}

fn words_of(items: &[ChatItem]) -> Vec<String> {
    let users = items.iter().filter_map(|item| match &item.body {
        ItemBody::User { text, .. } => Some(text.as_str()),
        _ => None,
    });
    parts_of(users)
}

fn parts_of<'a>(texts: impl Iterator<Item = &'a str>) -> Vec<String> {
    let parts = texts.flat_map(|text| text.split("\n\n"));
    parts
        .filter(|part| !part.is_empty())
        .map(str::to_owned)
        .collect()
}

fn counted(words: &[String]) -> BTreeMap<String, usize> {
    let mut counts = BTreeMap::new();
    for word in words {
        *counts.entry(word.clone()).or_default() += 1;
    }
    counts
}

/// What another engine knows of the conversation as well.
fn lasting(items: &[ChatItem]) -> Vec<String> {
    let lasts = |item: &&ChatItem| match &item.body {
        ItemBody::Card(card) => matches!(card.ask, CardAsk::PlanReview { .. }),
        ItemBody::Notice { .. } => item.id.starts_with("notice-said-"),
        _ => true,
    };
    // That the person said no is only known here where the program was gone by then.
    // What became of a plan the next message tells; where none came it asks again.
    let row = |item: &ChatItem| match &item.body {
        ItemBody::Card(card) => match &card.ask {
            CardAsk::PlanReview { plan, .. } => format!("{} said {plan}", item.id),
            _ => unreachable!("left out"),
        },
        _ => format!("{} {}", item.id, line_of(item)),
    };
    let row = |item| row(item).trim_end_matches(" refused").to_owned();
    items.iter().filter(lasts).map(row).collect()
}

impl Day {
    pub fn new(seed: u64) -> Self {
        let mut dice = Dice::new(seed);
        let mut config = config(AgyStart::New);
        if dice.is_in(50) {
            config.person = PersonMessages::AtOnce;
        } else if dice.is_in(40) {
            // As a member of a crew.
            config.person = PersonMessages::NextStep;
        }
        let is_refusing = dice.is_in(50);
        let has_plugin_off = dice.is_in(60);
        let mut talk = Talk::new(config);
        talk.log.push(format!("day {seed}"));
        Self {
            talk,
            agy: Program::default(),
            dice,
            is_alive: false,
            said: BTreeMap::new(),
            images: Vec::new(),
            replies: Vec::new(),
            count: 0,
            may_repeat: false,
            yeses: 0,
            order: Vec::new(),
            kept: BTreeSet::new(),
            engines: 0,
            is_ending: false,
            is_refusing,
            has_stopped: false,
            said_since_stop: None,
            stopped: waits::Stopped::default(),
            told_before: 0,
            has_plugin_off,
            is_plugin_on: true,
            is_to_plan: false,
            has_word: false,
            refused_since: (0, 0),
            never_planned: 0,
            could_go: true,
            is_looking: false,
            late: 0,
        }
    }

    fn pick(&mut self, count: usize) -> usize {
        let count = i64::try_from(count).expect("a few");
        usize::try_from(self.dice.between(0, count)).expect("one of them")
    }

    fn note(&mut self, what: &str) {
        self.talk.log.push(what.to_owned());
    }

    pub fn live(&mut self) {
        self.goes_by();
        self.ends();
    }

    /// What happened in it.
    pub fn log(&self) -> String {
        self.talk.log.join("\n")
    }

    fn goes_by(&mut self) {
        self.starts_program();
        for _ in 0..STEPS {
            let longest = match self.dice.between(0, 10) {
                0 => 30_000,
                1..=3 => 3_000,
                _ => 50,
            };
            let mut wait = self.dice.between(0, longest);
            self.has_looked();
            if wait > AT_ONCE_MS && self.is_alive {
                // It is never as late as that with what it was sent before.
                self.talk.advance(AT_ONCE_MS);
                self.agy.serve(&mut self.talk);
                wait -= AT_ONCE_MS;
            }
            self.talk.advance(wait);
            if self.dice.is_in(5) {
                // A terminal has it open, or some messages come at a bad time.
                let count = [0, 1, 2, u32::MAX][self.pick(4)];
                self.note(&format!("turns down {count}"));
                self.agy.turns_down(count);
            }
            if self.is_refusing {
                self.agy.refuses_modes = self.dice.is_in(40);
                self.agy.refuses_pictures = self.dice.is_in(40);
            }
            if self.has_plugin_off && self.dice.is_in(6) {
                self.plugin_is(!self.is_plugin_on);
            }
            if self.talk.engine.is_ended() || self.dice.is_in(1) {
                self.next_engine();
            } else if self.dice.is_in(35) {
                self.person_acts();
            } else {
                self.program_acts();
            }
            self.hears();
            self.sees_kept();
            self.checks_askers();
            self.nothing_goes_unagreed();
            self.nothing_goes_unplanned();
            self.what_was_stopped_waits();
            if self.dice.is_in(30) {
                self.nobody_is_stuck();
            }
            if self.dice.is_in(5) {
                self.talk.check();
            }
        }
    }

    fn sees_kept(&mut self) {
        let queue = &self.talk.viewer.queue;
        if queue.iter().any(|entry| entry.is_failed) {
            self.kept
                .extend(queue.iter().map(|entry| entry.text.clone()));
        }
    }

    /// The program reads what it was sent, sooner or later. The relay may look for seconds first
    /// whether anything guards a plan.
    fn hears(&mut self) {
        self.is_looking = self.is_alive && self.agy.unguarded.is_some() && self.dice.is_in(50);
        if self.is_alive && !self.is_looking && self.dice.is_in(80) {
            self.agy.serve(&mut self.talk);
        }
    }

    fn has_looked(&mut self) {
        if !std::mem::take(&mut self.is_looking) || !self.is_alive {
            return;
        }
        let looks = self.dice.between(0, 6_000);
        self.talk.advance(looks);
        let before = self.agy.refused_to_begin().len();
        self.agy.serve(&mut self.talk);
        if looks > AT_ONCE_MS {
            let refused = &self.agy.refused_to_begin()[before..];
            let is_apps = |words: &&String| {
                let mut parts = words.split("\n\n");
                parts.any(|part| self.is_apps_own(part))
            };
            self.late += refused.iter().filter(is_apps).count();
        }
    }

    /// How often something that the app itself said, and that was to begin a turn, was turned
    /// down only seconds later.
    pub fn late(&self) -> usize {
        self.late
    }

    fn starts_program(&mut self) {
        // What was written to the one before is gone with it.
        self.talk.take_sent();
        let had_given_way = self.talk.engine.has_plan_given_way();
        self.talk.fact(AgyFact::PluginOff(!self.is_plugin_on));
        if self.talk.engine.has_plan_given_way() && !had_given_way {
            let waits = self.talk.viewer.queue.iter();
            self.agy.is_to_plan(waits.map(|entry| entry.text.clone()));
        }
        self.talk.fact(AgyFact::RelayOpened);
        self.is_alive = true;
        self.hears();
    }

    /// Another engine with another program takes the conversation up.
    fn next_engine(&mut self) {
        self.note("next engine");
        self.stopped = waits::Stopped::default();
        self.engines += 1;
        let waiting = self.talk.engine.waiting();
        let went_in_vain = waiting
            .iter()
            .any(|one| one.message.is_held && one.in_vain >= 2);
        if went_in_vain || self.talk.engine.usage_limit().is_some() {
            // What these keep another engine sends by itself.
            self.agy.is_agreed();
        }
        self.dies();
        self.talk.config.mode = if self.talk.engine.has_plan_given_way() {
            // What the daemon keeps.
            Some(PermissionModeId::Plan)
        } else {
            self.talk.engine.chat_controls().mode
        };
        self.mode_is_chosen(self.talk.config.mode == Some(PermissionModeId::Plan));
        let talk = std::mem::replace(&mut self.talk, Talk::new(config(AgyStart::New)));
        let is_guarded = talk.is_guarded;
        self.talk = talk.taken_up();
        self.talk.is_guarded = is_guarded;
        self.told_before = self.times_told();
        self.starts_program();
    }

    fn dies(&mut self) {
        if self.is_alive {
            self.agy.dies();
            self.is_looking = false;
            self.is_alive = false;
            self.may_repeat = true;
        }
    }

    fn new_words(&mut self) -> String {
        self.count += 1;
        if self.dice.is_in(25) {
            ["Go on.", "Yes.", "Again."][self.pick(3)].to_owned()
        } else if self.dice.is_in(10) {
            // A command where it opens the message, and nowhere else.
            let words = ["/goal m", "log /goal\n/goal /plan m", "/plan a /goal m"][self.pick(3)];
            format!("{words}{}", self.count)
        } else {
            format!("m{}", self.count)
        }
    }

    fn takes(&mut self, words: &str, images: &[ChatImage]) {
        if !words.is_empty() {
            *self.said.entry(words.to_owned()).or_default() += 1;
        }
        self.images
            .extend(images.iter().map(|image| image.id.clone()));
    }

    /// A card says whose subagent asks, or that one does, and never another's name.
    fn checks_askers(&self) {
        for card in self.talk.waiting_cards() {
            if let Some(name) = self.agy.asker(&card) {
                let shown = self.talk.asker(&card).expect("a subagent asks");
                assert!(shown.is_empty() || shown == name, "{shown} is {name}");
            }
        }
    }

    fn person_acts(&mut self) {
        let cards = self.talk.waiting_cards();
        if !cards.is_empty() && self.dice.is_in(50) {
            self.answers();
            return;
        }
        match self.dice.between(0, 100) {
            0..=54 => self.writes(),
            55..=66 => {
                self.note("stop");
                self.person_stops();
                let _ = self.talk.stop();
            }
            67..=78 => self.takes_back(),
            79..=84 => {
                let mode = ["default", "plan", "acceptEdits", "bypass"][self.pick(4)];
                self.note(mode);
                if self.talk.set_mode(mode).is_ok() {
                    self.mode_is_chosen(mode == "plan");
                }
            }
            85..=88 => {
                let _ = self.talk.set_model("gemini-3-argon");
            }
            89..=92 => {
                let _ = self.talk.set_effort("low");
            }
            93..=96 => {
                self.note("retry");
                self.person_agrees();
                let _ = self.talk.command(json!({ "kind": "retry" }));
            }
            _ => {
                self.note("tell now");
                self.person_agrees();
                let _ = self.talk.desktop(json!({ "kind": "tellNow" }));
            }
        }
    }

    fn writes(&mut self) {
        let mut words = self.new_words();
        let mut images = Vec::new();
        if self.dice.is_in(15) {
            images.push(image(&format!("img-{}", self.count)));
            if self.dice.is_in(30) {
                words.clear();
            }
        }
        let key = format!("k{}", self.count);
        let way = self.dice.between(0, 11);
        let is_persons = !(6..=7).contains(&way);
        if self.is_refusing && !is_persons {
            // One of the app's own whose picture is refused would wait for the person as well.
            images.clear();
            if words.is_empty() {
                words = format!("m{}", self.count);
            }
        }
        self.note(&format!("write {words} {} {way}", images.len()));
        self.stopped = waits::Stopped::default();
        if is_persons {
            self.person_agrees();
            self.person_says(&words);
        }
        let taken = match way {
            0..=5 => self.talk.send_as(&key, &words, images.clone()),
            6 | 7 => self.talk.next_step(&key, &words, images.clone()),
            10 if images.is_empty() => self.talk.send_into_turn(&words),
            _ if images.is_empty() => self.talk.send_now(&words),
            _ => self.talk.send_as(&key, &words, images.clone()),
        };
        if taken.is_ok() {
            self.takes(&words, &images);
            if words.ends_with(&format!("m{}", self.count)) {
                self.order.push(Once {
                    words: words.clone(),
                    is_persons,
                    is_urgent: (way == 10 && images.is_empty()) || self.is_always_urgent(),
                    engine: self.engines,
                });
            }
            if way < 6 && self.dice.is_in(10) {
                // Pressed twice, or the answer was lost.
                self.talk
                    .send_as(&key, &words, images)
                    .expect("the same answer");
            }
        }
    }

    fn takes_back(&mut self) {
        let count = self.talk.viewer.queue.len();
        if count == 0 {
            return;
        }
        let at = self.pick(count);
        let queue = &self.talk.viewer.queue;
        let entry = queue[at].clone();
        let unqueue = json!({ "kind": "unqueue", "entry": entry.id });
        if self.talk.command(unqueue).is_ok() {
            self.note(&format!("take back {}", entry.text));
            self.is_taken_back(&entry.text);
            if entry.text == YES {
                self.yeses -= 1;
            } else if !entry.text.is_empty() {
                *self.said.get_mut(&entry.text).expect("said") -= 1;
            }
            self.images
                .retain(|image| entry.images.iter().all(|taken| taken.id != *image));
        }
    }

    /// Picks some, writes something, or skips it.
    fn answers_questions(&mut self, questions: &[Question]) {
        if self.dice.is_in(20) {
            self.note("skip");
            self.talk.answers_questions(&[]).expect("skipped");
            return;
        }
        let given: Vec<(Vec<usize>, String)> = questions
            .iter()
            .map(|question| {
                let first = self.pick(question.options.len());
                let second = self.pick(question.options.len());
                let picked = match (question.is_multi, self.pick(4)) {
                    (_, 0) => Vec::new(),
                    (true, 1) if first != second => vec![first, second],
                    _ => vec![first],
                };
                let is_own = picked.is_empty() || self.dice.is_in(20);
                let own = if is_own { "/goal of mine" } else { "" };
                (picked, own.to_owned())
            })
            .collect();
        self.note(&format!("fill {given:?}"));
        let given: Vec<(&[usize], &str)> = given
            .iter()
            .map(|(picked, own)| (picked.as_slice(), own.as_str()))
            .collect();
        self.talk.answers_questions(&given).expect("answered");
    }

    fn answers_plan(&mut self) {
        let way = if self.is_ending { 9 } else { self.pick(10) };
        self.person_agrees();
        self.note(&format!("plan {way}"));
        let mut note = String::new();
        let decision = match way {
            0..=3 => json!({ "kind": "approve", "then": "acceptEdits" }),
            4 | 5 => json!({ "kind": "approve", "then": "default" }),
            6..=8 => {
                note = self.new_words();
                json!({ "kind": "keepPlanning", "note": note })
            }
            _ => json!({ "kind": "keepPlanning", "note": "" }),
        };
        if self.talk.answers_plan(decision).is_ok() {
            self.yeses += usize::from(way <= 5);
            if way <= 8 {
                self.mode_is_chosen(way > 5);
            }
            if !note.is_empty() {
                self.takes(&note, &[]);
            }
        } else {
            // It cannot go on from it while nothing guards a plan.
            let modes = self.talk.engine.chat_controls().modes;
            let has_plans = modes.contains(&PermissionModeId::Plan);
            assert!(!note.is_empty() && !has_plans, "plan {way} is refused");
            let put_away = json!({ "kind": "keepPlanning", "note": "" });
            self.talk.answers_plan(put_away).expect("answered");
        }
    }

    fn answers(&mut self) {
        if self.talk.asked_plan().is_some() {
            self.answers_plan();
            return;
        }
        if let Some(questions) = self.talk.asked_questions() {
            self.answers_questions(&questions);
            return;
        }
        match self.dice.between(0, 10) {
            0..=5 => self.talk.answers("allow", None),
            6 => self.talk.answers("allowSession", None),
            7 => self.talk.answers("deny", None),
            _ => {
                let why = self.new_words();
                self.note(&format!("deny {why}"));
                self.talk.answers("deny", Some(&why));
                self.takes(&why, &[]);
            }
        }
        self.note("answered");
    }

    fn program_acts(&mut self) {
        if !self.is_alive {
            self.starts_program();
            return;
        }
        let is_at_rest = self.agy.is_at_rest() && !self.is_busy();
        if is_at_rest && self.talk.engine.is_open() && self.dice.is_in(6) {
            self.goes_on_elsewhere();
            return;
        }
        if self.dice.is_in(2) {
            self.note("breaks");
            self.dies();
            match self.dice.between(0, 4) {
                0 | 1 => self.talk.fact(AgyFact::RelayExited),
                2 => self.starts_program(),
                // Its line is cut, and the engine hears that now or as the next one opens.
                _ if self.dice.is_in(50) => self.talk.fact(AgyFact::RelayLost),
                _ => {}
            }
            return;
        }
        if self.agy.is_unasked() {
            // Whether it acts by itself or for a message it just read nobody could tell.
            self.agy.serve(&mut self.talk);
        }
        if self.agy.behind() > 0 && !self.agy.is_stuck() && self.dice.is_in(15) {
            self.goes_on_behind();
            return;
        }
        if self.agy.helpers() > 0 && !self.agy.is_stuck() && self.dice.is_in(30) {
            self.helper_acts();
            return;
        }
        if !self.agy.is_running() || self.agy.is_stuck() || self.agy.waits_for_person() {
            return;
        }
        if self.agy.has_call() {
            if self.dice.is_in(40) {
                self.note("done");
                self.agy.is_done(&mut self.talk, "fine");
            } else if self.dice.is_in(30) {
                let is_daemon = self.dice.is_in(30);
                self.note(&format!("goes behind {is_daemon}"));
                self.agy.goes_behind(is_daemon);
            }
            return;
        }
        match self.dice.between(0, 100) {
            0..=39 => self.replies(),
            40..=44 => {
                let count = 1 + self.pick(9);
                self.note(&format!("ask {count}"));
                self.agy.asks(&mut self.talk, count);
            }
            45..=49 => {
                self.count += 1;
                let plan = format!("# Plan {}", self.count);
                self.note(&plan);
                self.agy.plans(&mut self.talk, &plan);
            }
            50..=55 => {
                let name = ["Ada", "Bob", "Cid"][self.pick(3)];
                self.note(&format!("sends off {name}"));
                self.agy.sends_off(&mut self.talk, name);
            }
            56 if self.agy.helpers() > 0 => {
                if self.dice.is_in(50) {
                    self.note("ends all");
                    self.agy.ends_all(&mut self.talk);
                } else {
                    let at = self.pick(self.agy.helpers());
                    self.note(&format!("ends {at}"));
                    self.agy.ends_one(&mut self.talk, at);
                }
            }
            56..=69 => {
                self.note("call");
                self.count += 1;
                let command = format!("make {}", self.dice.between(0, 6));
                let is_asking = self.dice.is_in(50);
                self.agy.calls(&mut self.talk, &command, is_asking);
            }
            70..=91 => {
                self.finishes();
                if self.dice.is_in(10) {
                    self.agy.says_late(&mut self.talk);
                }
            }
            _ => {
                let error = ERRORS[self.pick(3)];
                let is_stuck = self.agy.has_joined() && self.dice.is_in(70);
                self.note(&format!("fail {is_stuck}"));
                self.may_repeat |= is_stuck;
                let was_unasked = self.agy.is_unasked();
                self.agy.fails(&mut self.talk, error, is_stuck);
                if was_unasked {
                    // Whatever calls the model on again, its answer takes the service a while.
                    self.talk.advance(400);
                }
            }
        }
    }

    /// One of the subagents does something, or is done.
    fn helper_acts(&mut self) {
        let at = self.pick(self.agy.helpers());
        match (self.agy.helper_call(at), self.pick(10)) {
            (Some(true), _) | (Some(false), 5..) => {}
            (Some(false), _) => {
                self.note(&format!("helper {at} ran"));
                self.agy.helper_call_is_done(&mut self.talk, at);
            }
            (None, 0) => {
                self.note(&format!("helper {at} sends off"));
                self.agy.helper_sends_off(at);
            }
            (None, 1..=5) => {
                let command = format!("make {}", self.dice.between(0, 6));
                let is_asking = self.dice.is_in(50);
                self.note(&format!("helper {at} calls {is_asking}"));
                self.agy
                    .helper_calls(&mut self.talk, at, &command, is_asking);
            }
            (None, _) => {
                self.note(&format!("helper {at} is done"));
                self.agy.helper_is_done(&mut self.talk, at);
            }
        }
    }

    /// The person goes on with it in a terminal, and the program here is given nothing more.
    fn goes_on_elsewhere(&mut self) {
        for _ in 0..self.dice.between(0, 3) {
            let words = self.new_words();
            self.count += 1;
            let answer = format!("w{} ", self.count);
            self.note(&format!("elsewhere {words}"));
            self.agy.is_written_beside(&words, &answer);
            self.takes(&words, &[]);
            self.replies.push(answer);
        }
        let may_repeat = self.may_repeat;
        if self.dice.is_in(70) {
            self.writes();
        }
        if self.dice.is_in(10) {
            self.note("stop");
            self.person_stops();
            let _ = self.talk.stop();
        }
        self.talk.take_sent();
        self.dies();
        // It was given nothing, and everybody knows.
        self.may_repeat = may_repeat;
        self.talk.fact(AgyFact::WrittenBeside);
        if self.dice.is_in(30) {
            self.next_engine();
            self.may_repeat = may_repeat;
        }
    }

    /// One of the commands ends, or a job for every hour has its hour.
    fn goes_on_behind(&mut self) {
        if self.dice.is_in(70) {
            let at = self.pick(self.agy.behind());
            self.note(&format!("done behind {at}"));
            self.agy.behind_is_done(&mut self.talk, at, "fine");
        } else {
            self.note("wakes");
            self.agy.is_woken();
        }
    }

    fn replies(&mut self) {
        self.count += 1;
        let words = format!("w{} ", self.count);
        self.note(&format!("says {words}"));
        self.agy.says(&mut self.talk, &words);
        self.replies.push(words);
    }

    /// The model's last answer. To one with nothing in it the real one asks again: where nobody
    /// says that the turn is over, there are always words.
    fn finishes(&mut self) {
        let goes_on = self.agy.behind() + self.agy.helpers() > 0;
        let is_unsaid = goes_on || self.agy.is_unasked();
        if is_unsaid && !self.agy.is_speaking() {
            self.replies();
        }
        self.note("end");
        self.agy.count(&mut self.talk);
        self.agy.ends(&mut self.talk);
    }

    /// Somebody turns the plugin on or off, and nobody tells the conversation. The relay sees it,
    /// or it cannot tell.
    fn plugin_is(&mut self, is_on: bool) {
        let is_unsure = self.agy.unguarded == Some(UNSURE);
        if is_on == self.is_plugin_on && !is_unsure {
            return;
        }
        self.is_plugin_on = is_on;
        let is_unsure = !is_on && self.dice.is_in(20);
        self.agy.unguarded = match (is_on, is_unsure) {
            (true, _) => None,
            (false, true) => Some(UNSURE),
            (false, false) => Some(UNGUARDED),
        };
        self.talk.is_guarded = (!is_unsure).then_some(is_on);
        self.note(&format!("plugin on {is_on} unsure {is_unsure}"));
    }

    /// Everybody finishes what they began.
    fn settles(&mut self) {
        self.plugin_is(true);
        self.agy.refuses_modes = false;
        self.agy.refuses_pictures = false;
        let mut waits = 0;
        for _ in 0..300 {
            if self.talk.engine.is_ended() {
                self.next_engine();
            }
            if !self.is_alive {
                self.starts_program();
            }
            self.agy.serve(&mut self.talk);
            self.sees_kept();
            if !self.talk.waiting_cards().is_empty() {
                self.answers();
            } else if self.agy.has_call() {
                self.agy.is_done(&mut self.talk, "fine");
            } else if self.agy.is_running() && !self.agy.is_stuck() {
                self.finishes();
            } else if self.agy.helpers() > 0 && !self.agy.is_stuck() {
                if self.agy.helper_call(0) == Some(false) {
                    self.agy.helper_call_is_done(&mut self.talk, 0);
                } else {
                    self.agy.helper_is_done(&mut self.talk, 0);
                }
            } else if self.agy.is_running() || self.is_busy() || self.has_subagents() {
                // Of one that was done while the model was at work nobody hears, for ten minutes.
                waits += 1;
                self.talk.advance(if waits > 60 { 10_000 } else { 1_000 });
            } else {
                self.talk.check();
                return;
            }
        }
        panic!("it stays busy for ever: {:?}", self.talk.picture());
    }

    fn has_subagents(&self) -> bool {
        let mut subagents = self.talk.subagents().into_iter();
        subagents.any(|line| line.contains("Running"))
    }

    fn is_busy(&self) -> bool {
        ![ConversationState::Idle, ConversationState::Failed].contains(&self.talk.state())
    }

    fn ends(&mut self) {
        self.note("the end");
        self.settles();
        self.the_apps_own_go_by_themselves();
        // What a failure kept back goes with the person's next word.
        for _ in 0..4 {
            self.count += 1;
            let last = format!("m{}", self.count);
            self.nothing_goes_unagreed();
            self.nothing_goes_unplanned();
            self.person_agrees();
            if self.talk.send_now(&last).is_ok() {
                self.takes(&last, &[]);
            }
            self.settles();
        }
        self.nothing_is_lost();
        let mut before = lasting(&self.standing());
        // What goes on behind ends with the program.
        for call in self.agy.behind_calls() {
            let is_it = |row: &&mut String| row.starts_with(&format!("{call} "));
            let row = before.iter_mut().find(is_it).expect("its row");
            *row = row.replace(": done", ": stopped");
        }
        self.is_ending = true;
        self.next_engine();
        self.settles();
        let mut after = lasting(&self.standing());
        // One that a stop ended when its turn was over is told as failed, and nothing says why.
        for row in after.iter_mut().filter(|row| row.ends_with(": error")) {
            let stopped = row.replace(": error", ": stopped");
            if before.contains(&stopped) {
                *row = stopped;
            }
        }
        assert_eq!(after, before, "taken up once more");
        self.nothing_is_lost();
    }

    /// All rows, but for one that `agy` turned down as the model just did something else, which
    /// looked as if that had read it: it goes again, and stands there twice for this engine alone.
    fn standing(&mut self) -> Vec<ChatItem> {
        let mut all = self.talk.everything();
        let said = &self.talk.said;
        all.retain(|item| {
            let mut own = said.iter().filter(|said| said.id == item.id);
            !own.any(|said| said.is_unheard && said.is_joined && said.print.is_empty())
        });
        all
    }

    fn nothing_is_lost(&mut self) {
        assert_eq!(self.talk.viewer.queue, [], "something never goes");
        let all = self.standing();
        self.said.retain(|_, count| *count > 0);
        // One that ended every program it went to stands there, and once more where it went then.
        let is_given_up = |id: &str| {
            let mut said = self.talk.said.iter();
            said.any(|said| said.id == id && said.keys.is_empty() && said.woken.is_none())
        };
        let all: Vec<ChatItem> = all
            .into_iter()
            .filter(|item| !is_given_up(&item.id))
            .collect();
        assert_eq!(counted(&words_of(&all)), self.said, "what the person said");
        let images = all.iter().filter_map(|item| match &item.body {
            ItemBody::User { images, .. } => Some(images),
            _ => None,
        });
        let mut images: Vec<String> = images.flatten().map(|image| image.id.clone()).collect();
        images.sort();
        self.images.sort();
        assert_eq!(images, self.images, "pictures");
        let mut heard = counted(&parts_of(self.agy.asked().into_iter()));
        let yeses = heard.remove(YES).unwrap_or_default();
        // One that waited for a mode that was refused never went, and the plan asked again.
        let has_come_back = self.agy.refused_modes() > 0;
        assert!(
            yeses >= self.yeses || has_come_back,
            "a yes was never heard"
        );
        assert!(yeses <= self.yeses || self.may_repeat, "a yes went twice");
        // Stopped by the person, and the program was gone before it read them.
        let stopped = self
            .talk
            .said
            .iter()
            .filter(|said| !said.keys.is_empty())
            .filter_map(|said| said.words.as_deref());
        for words in parts_of(stopped) {
            *heard.entry(words).or_default() += 1;
        }
        // The person reads that theirs did not go, and nobody reads that of the app's own.
        for words in &self.agy.not_sent {
            let mut order = self.order.iter();
            let is_apps = order.any(|one| !one.is_persons && one.words == *words);
            assert!(!is_apps, "the app's own is gone: {words}");
        }
        // Stopped before the model read them, they were to go again.
        let has_unheard = self.talk.said.iter().any(|said| said.is_unheard);
        let may_repeat = self.may_repeat || (has_unheard && self.agy.has_dropped_unread());
        self.nothing_overtakes();
        self.first_said_goes_first();
        for (words, count) in &self.said {
            let heard = heard.get(words).copied().unwrap_or_default();
            assert!(heard >= *count, "{words} was never heard");
            assert!(heard == *count || may_repeat, "{words} went twice");
        }
        // One that was read into a turn that broke off is `agy`'s for good.
        let is_known = |words| self.said.contains_key(words) || may_repeat;
        assert!(heard.keys().all(is_known), "taken back, and gone");
        // Only what the person began a message with was one, and `agy` had it no more often.
        let commands = self.agy.commands().iter();
        for (name, count) in counted(&commands.map(|name| (*name).to_owned()).collect::<Vec<_>>()) {
            let begins = |words: &&String| words.split_whitespace().next() == Some(&name);
            let meant: usize = heard
                .iter()
                .filter(|(words, _)| begins(words))
                .map(|(_, count)| count)
                .sum();
            assert!(count <= meant, "{name} was taken where nobody meant it");
        }
        let shown: Vec<&str> = all
            .iter()
            .filter_map(|item| match &item.body {
                ItemBody::Assistant { text, .. } => Some(text.as_str()),
                _ => None,
            })
            .collect();
        let shown = shown.join(" ");
        for words in &self.replies {
            let words = words.trim();
            let count = shown.split_whitespace().filter(|one| *one == words).count();
            assert_eq!(count, 1, "{words} of the model's");
        }
    }
}
