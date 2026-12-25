//! The plugin's answers to `fill_prompt`, and what was typed, as the queue's tests read them.

use cm_chat::conversation::{Config, Observation, PersonMessages, Request};
use cm_chat_proto::{ConversationState, ItemBody, ViewerKind, notice};
use serde_json::{Value, json};

use super::{Harness, config, event, hello, image, ready, turn_end, turn_start, user};

/// What the plugin finds in the box: the words, something else, or nothing.
pub const THERE: Option<&str> = None;
pub const ELSE: Option<&str> = Some("draft");
pub const GONE: Option<&str> = Some("absent");

/// How long a message waits for a plugin that never answers until its Enter.
pub const UNANSWERED_MS: i64 = 30_100;

/// What the plugin was asked about the box, in order.
pub fn asked(harness: &Harness) -> Vec<Value> {
    harness.sent("fill_prompt")
}

/// The plugin's answer to the `at`th thing it was asked.
pub fn answer(harness: &mut Harness, at: usize, refusal: Option<&str>) {
    let request_id = asked(harness)[at]["requestId"].clone();
    harness.line(event(
        json!({ "kind": "prompt_filled", "requestId": request_id,
        "isFilled": refusal.is_none(), "refusal": refusal }),
    ));
}

/// What each thing it was asked was: a fill, a look, a look since the paste, or to empty the box.
pub fn kinds(harness: &Harness) -> Vec<&'static str> {
    let kind = |fill: &Value| match (&fill["over"], &fill["isPasted"]) {
        (Value::Null, _) => "fill",
        _ if fill["text"] == " " => "empty",
        (_, Value::Null) => "look",
        _ => "once",
    };
    asked(harness).iter().map(kind).collect()
}

/// The last `fill_prompt`'s id.
pub fn last_fill(harness: &Harness) -> String {
    let fills = harness.sent("fill_prompt");
    fills.last().expect("a fill")["requestId"]
        .as_str()
        .expect("an id")
        .to_owned()
}

/// The plugin's answer to the last `fill_prompt`, and the moment before the Enter.
pub fn filled(harness: &mut Harness, refusal: Option<&str>) {
    let request_id = last_fill(harness);
    harness.line(event(
        json!({ "kind": "prompt_filled", "requestId": request_id,
        "isFilled": refusal.is_none(), "refusal": refusal }),
    ));
    harness.advance(100);
}

fn words(fill: &Value) -> String {
    fill["text"].as_str().unwrap_or_default().trim().to_owned()
}

/// The words the terminal's box was asked about, in order.
pub fn entered(harness: &Harness) -> Vec<String> {
    asked(harness).iter().map(words).collect()
}

/// The words that went into the box, without the looks at what it holds.
pub fn fills(harness: &Harness) -> Vec<String> {
    let mut fills = asked(harness);
    fills.retain(|fill| fill["over"].is_null());
    fills.iter().map(words).collect()
}

pub fn enters(harness: &Harness) -> usize {
    harness
        .typed()
        .iter()
        .filter(|typed| *typed == "\r")
        .count()
}

pub fn queue_texts(harness: &Harness) -> Vec<(String, bool)> {
    harness
        .viewer()
        .queue
        .iter()
        .map(|entry| (entry.text.clone(), entry.is_failed))
        .collect()
}

pub fn state(harness: &Harness) -> ConversationState {
    harness.viewer().status.expect("a status").state
}

pub fn queued(text: &str) -> (String, bool) {
    (text.to_owned(), false)
}

pub fn idle(person: PersonMessages) -> Harness {
    let mut harness = Harness::with(Config { person, ..config() });
    harness.lines(vec![ready(), hello()]);
    harness.requests.clear();
    harness
}

/// `ms` go by, and the plugin answers what it is asked by then.
pub fn looked(harness: &mut Harness, ms: i64, refusal: Option<&str>) {
    let before = asked(harness).len();
    harness.advance(ms);
    assert_eq!(asked(harness).len(), before + 1, "asked once in {ms} ms");
    answer(harness, before, refusal);
}

/// The terminal's box, and a plugin that does with it as it is asked.
pub struct TerminalBox {
    pub holds: String,
    /// What each Enter sent.
    pub sent: Vec<String>,
    answered: usize,
    typed: usize,
}

impl TerminalBox {
    /// What it was asked before is over.
    pub fn holding(harness: &Harness, words: &str) -> Self {
        Self {
            holds: words.to_owned(),
            sent: Vec::new(),
            answered: asked(harness).len(),
            typed: harness.typed().len(),
        }
    }

    pub fn pass(&mut self, harness: &mut Harness, ms: i64) {
        for _ in 0..ms / 100 {
            harness.advance(100);
            for typed in harness.typed().split_off(self.typed) {
                self.typed += 1;
                if typed == "\r" && !self.holds.is_empty() {
                    self.sent.push(std::mem::take(&mut self.holds));
                }
            }
            while let Some(question) = asked(harness).get(self.answered) {
                let over = question["over"].as_str().map(str::trim);
                let refusal = match over {
                    None if self.holds.is_empty() => THERE,
                    Some(_) if self.holds.is_empty() => GONE,
                    Some(over) if over == self.holds => THERE,
                    _ => ELSE,
                };
                if refusal == THERE {
                    self.holds = words(question);
                }
                answer(harness, self.answered, refusal);
                self.answered += 1;
            }
        }
    }
}

/// The CLI has `words`, and their turn goes by.
pub fn answered(harness: &mut Harness, words: &str) {
    harness.lines(vec![
        user(words),
        turn_start("t1"),
        turn_end("t1", "answer"),
    ]);
}

pub fn untaken(harness: &Harness) -> Vec<String> {
    let waiting = harness.conversation.untaken().into_iter();
    waiting.map(|message| message.key).collect()
}

pub fn not_started(harness: &Harness) -> usize {
    let is_told = |body: &ItemBody| matches!(body, ItemBody::Notice { code, .. } if code == notice::TURN_NOT_STARTED);
    let items = harness.items();
    items.iter().filter(|item| is_told(&item.body)).count()
}

/// The box is looked at before a picture goes there, and it is empty.
pub fn free_for_picture(harness: &mut Harness) {
    assert_eq!(kinds(harness).last(), Some(&"empty"), "looked at first");
    filled(harness, GONE);
}

/// The picture goes in ahead of its words, which the plugin puts behind it.
pub fn enter_with_picture(harness: &mut Harness) {
    let is_saving =
        matches!(harness.requests.last(), Some(Request::SaveImage { image }) if image == "p");
    assert!(is_saving);
    harness.line(json!({ "type": "image_saved", "id": "p", "path": "/cache/p.png" }));
    harness.screen(Observation::ImageMarkers(1));
    filled(harness, THERE);
}

pub fn sent_with_picture(person: PersonMessages) -> Harness {
    let mut harness = idle(person);
    let action = json!({ "kind": "send", "text": "look", "images": ["p"] });
    harness
        .command_from(ViewerKind::Desktop, "k1", action, vec![image("p")])
        .ok();
    free_for_picture(&mut harness);
    enter_with_picture(&mut harness);
    harness
}
