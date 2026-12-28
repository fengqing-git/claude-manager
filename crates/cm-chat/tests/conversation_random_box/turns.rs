//! What the CLI does with what its box sent: a turn for it, or at the running turn's next step.

use cm_chat::conversation::PersonMessages;
use serde_json::{Value, json};

use super::{Day, Happening};
use crate::support::{event, text, turn_end, turn_start, user};

fn read(words: &str) -> Value {
    event(json!({ "kind": "user_read", "text": words }))
}

/// The session file holds a prompt that begins so.
fn reference(words: &str) -> Value {
    let beginning: String = words.chars().take(200).collect();
    let reference = "55555555-2222-4333-8444-555555555555";
    event(json!({ "kind": "user_ref", "ref": reference, "text": beginning }))
}

fn compact(is_on: bool) -> Value {
    event(json!({ "kind": "compact", "isOn": is_on }))
}

/// What a turn has in store.
fn is_of_turn(what: &Happening) -> bool {
    matches!(
        what,
        Happening::Begins(_)
            | Happening::Step
            | Happening::Says
            | Happening::Compacted
            | Happening::Ends
    )
}

impl Day {
    pub(super) fn submit(&mut self, words: String) {
        self.writes(&format!("takes {words:?}"));
        self.taken.push(words.clone());
        let after = self.dice.between(20, 480) + std::mem::take(&mut self.begins_late);
        if self.hooks_until > self.harness.now {
            self.add(self.hooks_until + 50, Happening::Submitted(words.clone()));
        } else {
            self.tell(after, user(&words));
        }
        if self.turn.is_some() {
            let is_hook_free = self.hooks_until <= self.harness.now;
            if is_hook_free && self.dice.is_in(10) {
                self.hooks_until = self.harness.now + after + self.dice.between(500, 12_000);
            }
            self.behind.push(words);
            return;
        }
        self.is_behind_early = false;
        // The person's hooks may take their time, and may refuse it.
        let hooks = if self.dice.is_in(10) {
            let longest = if self.dice.is_in(30) { 90_000 } else { 12_000 };
            self.dice.between(500, longest)
        } else {
            0
        };
        let begins = after + hooks + 10;
        if hooks > 0 {
            self.hooks_until = self.harness.now + begins;
        }
        if self.dice.is_in(6) {
            self.turns += 1;
            self.turn = Some(self.turns);
            let at = self.awake(self.harness.now + begins);
            self.add(at, Happening::Refused(words));
        } else {
            self.will_begin(begins, vec![words]);
        }
    }

    /// A hook of the person's refuses it: the CLI puts it back into the box, and tells nobody.
    pub(super) fn refuses(&mut self, words: String) {
        let is_free = self.in_box.is_empty() && self.is_box_idle() && self.cover.is_none();
        if !is_free {
            return self.begins(vec![words]);
        }
        self.writes(&format!("a hook refuses {words:?}"));
        self.turn = None;
        let at = self.taken.iter().rposition(|taken| *taken == words);
        self.taken.remove(at.expect("taken"));
        self.in_box.clone_from(&words);
        self.refused.push(words);
        let behind = std::mem::take(&mut self.behind);
        if !behind.is_empty() {
            let after = self.dice.between(5, 200);
            self.will_begin(after, behind);
        }
    }

    fn will_begin(&mut self, after: i64, words: Vec<String>) {
        self.turns += 1;
        self.turn = Some(self.turns);
        let at = self.awake(self.harness.now + after);
        self.add(at, Happening::Begins(words));
    }

    pub(super) fn begins(&mut self, words: Vec<String>) {
        let turn = self.turn.expect("a turn");
        self.has_begun = true;
        for words in &words {
            self.tell(2, reference(words));
            self.tell(0, read(words));
        }
        self.tell(2, turn_start(&format!("t{turn}")));
        if self.is_own_turn(&words) {
            return self.stop("the plugin");
        }
        self.tells_step();
        let mut at = self.harness.now;
        for _ in 0..self.dice.between(1, 6) {
            at = self.will_say(at);
            at += self.dice.between(10, 1_500);
            at = self.awake(at);
            self.add(at, Happening::Step);
        }
        let at = self.will_say(at) + 20;
        self.add(at, Happening::Ends);
    }

    fn will_say(&mut self, at: i64) -> i64 {
        let at = at + self.dice.between(300, 4_000);
        let at = self.awake(at);
        self.add(at, Happening::Says);
        at
    }

    pub(super) fn says(&mut self) {
        let turn = self.turn.expect("a turn");
        self.count += 1;
        let block = format!("b{}", self.count);
        self.tell(2, text(&format!("t{turn}"), &block, "On it."));
    }

    fn tells_step(&mut self) {
        let step = json!({ "kind": "step", "model": "claude-opus-5-6", "effort": null });
        self.tell(2, event(step));
    }

    /// The CLI asks the model, with what was entered since the last time. It may have to compact
    /// the conversation first.
    pub(super) fn step(&mut self) {
        if self.dice.is_in(3) {
            return self.compacts();
        }
        // What a hook is at yet is not queued.
        if self.hooks_until <= self.harness.now {
            self.is_behind_early = false;
            for words in std::mem::take(&mut self.behind) {
                self.was_read(&words);
                self.tell(5, read(&words));
            }
        }
        self.tells_step();
    }

    fn compacts(&mut self) {
        let lasts = self.dice.between(2_000, 50_000);
        self.writes("the CLI compacts");
        self.tell(2, compact(true));
        let waits = std::mem::take(&mut self.to_come);
        for ((at, number), what) in waits {
            let at = at + if is_of_turn(&what) { lasts } else { 0 };
            self.to_come.insert((at, number), what);
        }
        self.add(self.harness.now + lasts, Happening::Compacted);
    }

    pub(super) fn compacted(&mut self) {
        self.tell(2, compact(false));
        self.step();
    }

    pub(super) fn stop(&mut self, who: &str) {
        self.writes(&format!("  {who} stops the turn"));
        if self.has_begun {
            self.to_come.retain(|_, what| !is_of_turn(what));
            self.ends("aborted");
        }
    }

    pub(super) fn ends(&mut self, reason: &str) {
        let Some(turn) = self.turn.take() else {
            return;
        };
        self.has_begun = false;
        self.has_stopped = reason == "aborted";
        if !self.has_stopped {
            self.own.clear();
        }
        self.tell(5, turn_end(&format!("t{turn}"), reason));
        let behind = std::mem::take(&mut self.behind);
        let is_early = std::mem::take(&mut self.is_behind_early);
        if behind.is_empty() {
            return;
        }
        // It goes on by itself with what it had queued. A stopped turn's it may also let go of,
        // which only a goal's conversation looks after, for what it entered during that turn.
        let is_quiet = self.in_box.is_empty() && self.is_box_idle();
        let is_let_go = self.has_stopped && is_quiet && !is_early && self.dice.is_in(40);
        if !is_let_go || self.person != PersonMessages::AtOnce {
            let hooks = (self.hooks_until - self.harness.now).max(0);
            let after = if hooks > 0 { hooks + 60 } else { 0 } + self.dice.between(5, 200);
            return self.will_begin(after, behind);
        }
        for words in &behind {
            let at = self.taken.iter().rposition(|taken| taken == words);
            self.taken.remove(at.expect("taken"));
        }
        if self.dice.is_in(60) {
            self.in_box = behind.join("\n");
            self.writes(&format!("the CLI gives back {:?}", self.in_box));
        } else {
            self.writes(&format!("the CLI lets go of {behind:?}"));
        }
    }
}
