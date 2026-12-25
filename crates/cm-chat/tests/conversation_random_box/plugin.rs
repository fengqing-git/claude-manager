//! The app's plugin: what it does to the box, one after the other, and to the turn.

use serde_json::{Value, json};

use super::{Day, Happening, holds};
use crate::support::event;

/// How long it gives what was pasted to show.
const PASTE_SHOWN_MS: i64 = 500;
/// What hangs at the box keeps the next waiting this long.
const BOX_WAIT_MS: i64 = 15_000;

/// What it is about to do to the box, and to say of it.
#[derive(Debug, Clone)]
pub(super) struct Fill {
    job: u64,
    asked: Value,
    text: Option<String>,
    refusal: Option<&'static str>,
    hangs: bool,
}

fn words_of(text: &str) -> String {
    text.split_whitespace().collect::<Vec<_>>().join(" ")
}

impl Day {
    pub(super) fn asks(&mut self, asked: Value) {
        if asked["type"] == "fill_prompt" {
            self.busy_at = self.harness.now;
        } else if asked["type"] != "abort" && asked["type"] != "own_words" {
            return;
        }
        self.writes(&format!("  asks {asked}"));
        if self.is_plugin_dead() {
            return;
        }
        let at = self.harness.now + self.dice.between(5, 80);
        let at = holds(&self.deaf, at).unwrap_or(at);
        self.asked_at = self.awake(at).max(self.asked_at + 1);
        self.add(self.asked_at, Happening::Asked(asked));
    }

    pub(super) fn asked_for(&mut self, asked: Value) {
        match asked["type"].as_str() {
            // Nothing that waits for the box holds these up.
            Some("abort") => self.stop("the conversation"),
            Some("own_words") => self
                .own
                .push(words_of(asked["text"].as_str().expect("words"))),
            _ => {
                self.jobs += 1;
                self.asked.insert(self.jobs, asked);
                if self.done.contains(&(self.jobs - 1)) || self.jobs == 1 {
                    self.takes_up(self.jobs);
                } else {
                    let tired_at = self.harness.now + BOX_WAIT_MS;
                    self.add(tired_at, Happening::TakenUp(self.jobs));
                }
            }
        }
    }

    pub(super) fn takes_up(&mut self, job: u64) {
        let Some(asked) = self.asked.remove(&job) else {
            return;
        };
        let is_pasted = asked["isPasted"] == true;
        let at = self.harness.now + if is_pasted { PASTE_SHOWN_MS } else { 1 };
        let at = self.awake(at);
        self.add(at, Happening::Read(job, asked));
    }

    /// Nothing is being done to the box, nor about to be.
    pub(super) fn is_box_idle(&self) -> bool {
        self.done.len() as u64 == self.jobs
    }

    /// `keepPrompt` and `fillPrompt` of the plugin.
    pub(super) fn read(&mut self, job: u64, asked: Value) {
        let words = words_of(self.shown());
        let text = asked["text"].as_str().unwrap_or_default().to_owned();
        let (text, refusal) = match asked["over"].as_str() {
            None if words.is_empty() => (Some(text), None),
            None => (None, Some("draft")),
            Some(_) if words.is_empty() => (None, Some("absent")),
            Some(over) => {
                let over = words_of(over);
                let is_twice = asked["isPasted"] == true && words == format!("{over} {over}");
                if words != over && !is_twice {
                    (None, Some("draft"))
                } else if text.trim().is_empty() {
                    (Some(String::new()), None)
                } else if is_twice {
                    (Some(format!("{over} ")), None)
                } else {
                    (None, None)
                }
            }
        };
        let at = self.harness.now + self.dice.between(1, 15);
        let at = self.awake(at);
        let hangs = holds(&self.held, at).filter(|_| refusal.is_none());
        let fill = Fill {
            job,
            asked,
            text,
            refusal,
            hangs: hangs.is_some(),
        };
        self.add(hangs.unwrap_or(at), Happening::Fill(fill));
    }

    pub(super) fn fill(&mut self, fill: Fill) {
        self.busy_at = self.harness.now;
        if let Some(text) = fill.text {
            // Nobody keeps apart what is written there while it hangs.
            if self.has_draft() && !fill.hangs {
                self.wrongs.push("a draft was written over".to_owned());
            }
            self.unseen = None;
            self.in_box = text;
        }
        let refusal = fill.refusal;
        self.writes(&format!(
            "the box holds {:?}, refusal {refusal:?}",
            self.in_box
        ));
        let answer = json!({ "kind": "prompt_filled", "requestId": fill.asked["requestId"],
            "isFilled": refusal.is_none(), "refusal": refusal });
        if holds(&self.mute, self.harness.now).is_none() {
            let after = self.dice.between(5, 80);
            self.tell(after, event(answer));
        }
        self.done.insert(fill.job);
        self.takes_up(fill.job + 1);
    }

    /// Of a turn that begins with `prompts`, right after one it stopped: nobody but the app asked
    /// for it, and it ends before it began.
    pub(super) fn is_own_turn(&mut self, prompts: &[String]) -> bool {
        let is_own = std::mem::take(&mut self.has_stopped)
            && prompts
                .iter()
                .all(|prompt| self.own.contains(&words_of(prompt)));
        self.own.clear();
        is_own
    }

    /// The running turn read `row`.
    pub(super) fn was_read(&mut self, row: &str) {
        let row = words_of(row);
        self.own.retain(|own| !row.contains(own.as_str()));
    }
}
