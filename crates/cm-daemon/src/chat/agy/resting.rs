//! A conversation whose program is not needed: it gives up its place to another one's, or ends
//! because somebody else is signed in now, and rests. The next message starts another program,
//! which goes on with the conversation. What the app only asks meanwhile, a relay without a
//! program answers.

use std::pin::Pin;
use std::sync::Arc;

use cm_chat::agy::{AgyFact, AgyInput};
use cm_proto::ChatHostRole;
use cm_proto::chat::{ConversationState, Timestamp};

use super::link::{Stage, Then};
use super::program::{self, Wants};
use super::programs::{Slot, Standing};
use super::refusals;
use super::runner::{AgyRunner, Reached, changed};
use crate::chat::recovery;

/// The place of the next program, where as many run as may.
pub(super) enum Place {
    Awaited(Pin<Box<dyn Future<Output = Slot> + Send>>),
    Taken(Slot),
}

/// Resolves as the place that is waited for is there.
pub(super) async fn placed(place: &mut Option<Place>) {
    match place {
        Some(Place::Awaited(slot)) => {
            let slot = slot.await;
            *place = Some(Place::Taken(slot));
        }
        _ => std::future::pending().await,
    }
}

impl AgyRunner {
    /// Whether the conversation stands still, whatever it left running.
    fn is_quiet(&self) -> bool {
        let state = self.conversation.state_but_for_own_card();
        let state = state.unwrap_or(self.shown_status.state);
        let is_still = matches!(state, ConversationState::Idle | ConversationState::Failed);
        is_still && self.is_reached() && !self.conversation.has_next()
    }

    /// Whether the program has the conversation open, and hears what it is told.
    pub(super) fn is_reached(&self) -> bool {
        self.link.is_up() && self.link.is_joined() && self.conversation.is_open()
    }

    /// Whether nothing is lost with the program. The commands it runs in the background end with
    /// it, such as the person's development server.
    fn is_idle(&self) -> bool {
        self.is_quiet() && self.conversation.background_count() == 0
    }

    /// Another conversation needs the place.
    pub(super) async fn make_room(&mut self) {
        if self.is_idle() {
            tracing::info!(host = %self.host.id, "a conversation with Antigravity rests, for another one to run");
            self.rest().await;
        } else {
            self.tell_standing();
        }
    }

    /// The others hear whether this one could make room for theirs.
    pub(super) fn tell_standing(&self) {
        if let Some(slot) = &self.link.slot {
            slot.stands(if self.is_closing || !self.is_reached() {
                Standing::Moving
            } else if self.is_idle() {
                Standing::Idle
            } else {
                Standing::Needed
            });
        }
    }

    /// Whether the program works as somebody who is not signed in any more, or with another key.
    pub(super) fn is_outdated(&self) -> bool {
        self.link.is_wanted()
            && self.link.works_as != self.around.accounts.sign_ins(self.host.instance)
    }

    /// The turn that runs goes on, and whoever was signed in before pays for no other message.
    pub(super) async fn tell_outdated(&mut self) {
        if self.is_outdated() && !std::mem::replace(&mut self.link.is_known_outdated, true) {
            let fact = AgyInput::Fact(AgyFact::AnotherSignIn);
            let effects = self.conversation.handle(Timestamp::now(), fact);
            self.apply(effects).await;
        }
    }

    /// The next message goes to a program that works as whoever is signed in now. What one runs in
    /// the background goes on until then, but where it was turned down with that sign-in.
    pub(super) async fn rest_if_outdated(&mut self) {
        let may_rest = self.is_idle() || (self.is_sign_in_doubted && self.is_quiet());
        if may_rest && !self.is_closing && self.is_outdated() {
            tracing::info!(host = %self.host.id, "somebody else is signed in to Antigravity now; a conversation goes on with another program");
            self.rest().await;
        }
    }

    /// Somebody's own `agy` may be in the same conversation. Not where nothing was said yet: there
    /// is no past to come back to.
    pub(super) fn tell_still(&mut self) {
        if self.is_idle() && self.conversation.has_run() {
            self.link.stands_still();
        }
    }

    /// Somebody else is signed in since the program started: it was not given what begins a turn,
    /// which goes to the next one.
    pub(super) async fn pass_on(&mut self) {
        tracing::info!(host = %self.host.id, "somebody else is signed in to Antigravity now; what waits goes to another program");
        self.rest_for(AgyFact::WrittenBeside).await;
    }

    /// Another program wrote in the conversation, of which this one knows nothing and would write
    /// over it: what waits goes to one that has read it. Where that one begins nothing either, the
    /// other still has the conversation, and what waits is kept for the person.
    pub(super) async fn read_anew(&mut self) {
        if std::mem::replace(&mut self.is_turned_away, true) {
            let error = refusals::open_in_terminal();
            tracing::warn!(host = %self.host.id, code = %error.code, "another program has a conversation with Antigravity");
            self.leave_program(AgyFact::WrittenBeside).await;
            self.refuse(error).await;
            return;
        }
        tracing::info!(host = %self.host.id, "another program wrote in a conversation with Antigravity; it is opened again");
        self.rest_for(AgyFact::WrittenBeside).await;
    }

    async fn rest(&mut self) {
        self.rest_for(AgyFact::RelayLost).await;
    }

    async fn rest_for(&mut self, fact: AgyFact) {
        self.is_sign_in_doubted = false;
        self.end_program(Then::Rest).await;
        self.leave_program(fact).await;
    }

    /// A program starts where one is needed and none is on its way.
    pub(super) fn wake(&mut self) {
        let is_waited_for = self.open_at.is_some() || self.opening.is_some();
        // What was said in it before this daemon is there to read once a program has it open.
        let is_needed = self.conversation.has_next() || !self.is_linked;
        if !is_needed {
            self.give_up_place();
            self.is_turned_away = false;
        }
        if self.link.stage == Stage::Resting && !is_waited_for {
            if is_needed && !matches!(self.place, Some(Place::Awaited(_))) {
                self.open_program();
            } else if !self.unasked.is_empty() && !self.link.has_way() {
                self.open_to_ask();
            }
        }
    }

    /// As many run as may, and each is needed. What is said here goes as soon as there is a place,
    /// in turn with the other conversations that wait for one.
    pub(super) fn await_place(&mut self) {
        tracing::info!(host = %self.host.id, "a conversation with Antigravity waits for a place among those that run");
        self.link.stage = Stage::Resting;
        self.host.set_recovery(Some(recovery::waiting_for_place()));
        let around = Arc::clone(&self.around);
        let account = self.host.instance;
        let turn = around.programs.wait(account);
        self.place = Some(Place::Awaited(Box::pin(async move {
            let mut changes = Some(around.accounts.changes());
            loop {
                let (_, places) = around.places(account);
                tokio::select! {
                    slot = turn.comes(places) => return slot,
                    // There may be more now.
                    () = changed(&mut changes, account) => {}
                }
            }
        })));
    }

    /// Nothing is to go any more.
    pub(super) fn give_up_place(&mut self) {
        if self.place.take().is_some() {
            self.host.set_recovery(None);
        }
    }

    /// A relay without a program, for what is asked while none runs.
    pub(super) fn open_to_ask(&mut self) {
        let host = Arc::clone(&self.host);
        let opener = Arc::clone(&self.around.opener);
        let role = program::role();
        self.opening = Some(Box::pin(async move {
            let relay = opener.open(&host, ChatHostRole::Bridge, role);
            Ok(relay
                .await
                .map_or_else(Reached::NoAnswers, Reached::Answers))
        }));
    }

    pub(super) fn greet_to_ask(&mut self) {
        let folder = self.folder.clone().unwrap_or_default();
        self.link
            .greet(program::opening(&self.host.id, &folder, Wants::Ask));
    }
}
