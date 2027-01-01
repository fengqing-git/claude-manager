//! What one input led to. A name `agy` gave and what is to be kept of the messages are written
//! down before anybody is shown the events; then the engine's requests are carried out.

use std::time::Duration;

use cm_chat::agy::past::AgyPast;
use cm_chat::agy::{AgyEffects, AgyFact, AgyInput, AgyNews, AgyRequest, AgySaid};
use cm_proto::chat::{ChatEvent, ChatEventBody, ChatRef, ItemBody, Timestamp};
use serde_json::json;

use super::listed::has_unknown_key;
use super::refusals::refusal;
use super::runner::AgyRunner;
use crate::chat::handle::RunnerEvent;

impl AgyRunner {
    pub(super) async fn apply(&mut self, effects: AgyEffects) {
        let AgyEffects {
            events,
            requests,
            named,
            titled,
            said,
            past,
            over,
            news,
            ..
        } = effects;
        if let Some(past) = &past {
            self.read_of(past);
        }
        let has_name = titled.is_some() && titled != self.title.name;
        if has_name {
            self.title.name = titled;
            self.retitle();
        }
        let is_named = named.is_some();
        if let Some(chat) = named {
            self.named(chat).await;
        }
        // Whoever was signed in before does not pay for a turn of whoever is now.
        let begins_turn = said.iter().any(|said| !said.is_joined) && requests.iter().any(is_prompt);
        self.is_passed_on |= begins_turn && !self.is_closing && self.is_outdated();
        if !said.is_empty() {
            self.keep(said, begins_turn).await;
        }
        let is_turn_over = events.iter().any(ends_turn);
        if !events.is_empty() {
            self.saw(&events);
        }
        if is_named || is_turn_over {
            self.list(Timestamp::now()).await;
        } else if let Some(at) = self.title.listed_at.filter(|_| has_name) {
            // `agy` names it behind its turn. Nothing was said in it since.
            self.list(at).await;
        }
        if !events.is_empty() {
            // Whoever hears of the events and reads the status at once reads what they led to.
            self.refresh_status();
            let _ = self.events.send(RunnerEvent::Events {
                chat: self.known_as.clone(),
                events: events.into(),
            });
        }
        if let Some(past) = past {
            self.kept.begin(past).await;
        }
        if !over.is_empty() {
            self.kept.add(over).await;
        }
        for request in requests {
            self.perform(request, begins_turn).await;
        }
        for news in news {
            match &news {
                AgyNews::KeyRefused { .. } | AgyNews::SignedOut => self.is_sign_in_doubted = true,
                AgyNews::Worked => self.is_sign_in_doubted = false,
                _ => {}
            }
            self.tell_news(news);
        }
        if is_turn_over {
            self.around.accounts.need_quota(self.host.instance);
        }
        self.after_input();
    }

    async fn perform(&mut self, request: AgyRequest, begins_turn: bool) {
        let begins = begins_turn && is_prompt(&request);
        match request {
            request if self.is_passed_on && is_prompt(&request) => {}
            AgyRequest::Send(line) => self.link.give(&line, begins),
            AgyRequest::SendWithImages { line, images } => {
                self.send_with(line, images, begins).await;
            }
            AgyRequest::StartTimer { id, after } => self.timers.start(id, millis(after)),
            AgyRequest::Close => self.is_close_asked = true,
        }
    }

    /// `agy` named the conversation: a new one or a fork, which went by a stand-in, or one nothing
    /// was said in, which it had forgotten since. The same log goes on; a name it gave before
    /// goes with those it had, by which lists tell that it is the same.
    async fn named(&mut self, chat: ChatRef) {
        let was_stand_in = std::mem::replace(&mut self.is_stand_in, false);
        let cwd = self.conversation.cwd().to_owned();
        self.kept.name(&chat.session, &cwd).await;
        if chat == self.known_as {
            self.tell_name();
            return;
        }
        let stand_in = std::mem::replace(&mut self.known_as, chat.clone());
        self.tell_name();
        if !was_stand_in {
            self.chain.push(stand_in.clone());
        }
        tracing::info!(host = %self.host.id, "Antigravity named the conversation");
        // Before it is given a message, and so before it calls any of them.
        let tools = &self.around.tools;
        tools.named(self.host.instance, &stand_in.session, &chat.session);
        self.host.rename_chat(chat.clone());
        self.desktop_shown = None;
        self.tasks_shown = None;
        self.refresh_status();
        let _ = self.events.send(RunnerEvent::Named { stand_in, chat });
    }

    /// The next program of whoever has the conversation open ends this one: its keeper is known by
    /// that name.
    pub(super) fn tell_name(&self) {
        if !self.is_stand_in {
            let id = &self.known_as.session;
            self.link.tell(&json!({ "type": "session", "id": id }));
        }
    }

    async fn keep(&mut self, said: Vec<AgySaid>, begins_turn: bool) {
        self.kept.say(said).await;
        // Whoever held the worktree may have left it. And no turn begins here while the
        // conversation is open in a terminal.
        self.link.tell_turn(begins_turn);
    }

    /// Writes down where the conversation stands, for the app's list: spoken in at `now`.
    async fn list(&mut self, now: Timestamp) {
        if self.is_stand_in {
            return;
        }
        let session = &self.known_as.session;
        self.title.listed_at = Some(now);
        let mut listed = self.title.listed(session, self.conversation.cwd(), now);
        if has_unknown_key(self.around.accounts.status(self.host.instance).as_ref()) {
            listed.preview = None;
        }
        let noted = self.around.listing.note(self.host.instance, listed).await;
        if let Err(error) = noted {
            tracing::warn!(host = %self.host.id, code = %error.code, "a conversation with Antigravity could not be put into the list");
        }
    }

    /// What it was called by its first message, long before this runner.
    fn read_of(&mut self, past: &AgyPast) {
        let mut items = past.turns.iter().flat_map(|turn| &turn.items);
        let first = items.find_map(|item| match &item.body {
            ItemBody::User { text, .. } => Some(text.clone()),
            _ => None,
        });
        if first.is_some() {
            self.title.first_words = first;
            self.retitle();
        }
    }

    /// What the runner keeps of the events themselves.
    fn saw(&mut self, events: &[ChatEvent]) {
        for event in events {
            match &event.body {
                ChatEventBody::StatusChanged { status } => self.shown_status = status.clone(),
                ChatEventBody::ControlsChanged { controls } => {
                    if controls.effort.is_some() {
                        self.effort.clone_from(&controls.effort);
                    }
                    if controls.mode.is_some() {
                        self.mode = controls.mode;
                    }
                    self.picked_model.clone_from(&controls.picked_model);
                    if self.picked_model.is_none() {
                        // `agy` has it no more, as with another way to sign in: a restart does
                        // not ask for it again.
                        self.config.launch.model = None;
                    }
                }
                ChatEventBody::ItemAdded { item } => {
                    if let ItemBody::User { text, .. } = &item.body
                        && self.title.first_words.is_none()
                    {
                        self.title.first_words = Some(text.clone());
                        self.retitle();
                    }
                }
                ChatEventBody::Ended { reason } => {
                    self.ended = Some(*reason);
                    // Whoever hears of the end finds the reason with the host.
                    if self.refused.is_none()
                        && let Some(why) = self.conversation.refusal()
                    {
                        let error = refusal(&why);
                        tracing::warn!(host = %self.host.id, code = %error.code, "Antigravity did not open the conversation");
                        self.say_refusal(error);
                    }
                }
                _ => {}
            }
        }
    }

    fn retitle(&mut self) {
        let title = self.title.of(&self.host.cwd);
        if title != self.conversation.title() {
            self.pending
                .push_back(AgyInput::Fact(AgyFact::Title(title)));
        }
    }
}

fn is_prompt(request: &AgyRequest) -> bool {
    match request {
        AgyRequest::Send(line) | AgyRequest::SendWithImages { line, .. } => {
            line["method"] == "session/prompt"
        }
        AgyRequest::StartTimer { .. } | AgyRequest::Close => false,
    }
}

fn ends_turn(event: &ChatEvent) -> bool {
    let ChatEventBody::ItemAdded { item } = &event.body else {
        return false;
    };
    matches!(item.body, ItemBody::TurnEnd { .. })
}

fn millis(after: Duration) -> u64 {
    u64::try_from(after.as_millis()).unwrap_or(u64::MAX)
}
