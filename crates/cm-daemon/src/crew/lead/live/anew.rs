//! Leaving the conversation for a new one on purpose: asked for by the person, or its record
//! grew too large to be taken up again ([`super::super::record`]). A turn under way ends first.

use std::sync::Arc;

use super::super::pending::Anew;
use super::super::record;
use super::super::run::Command;
use super::{Follow, Next};
use crate::chat::record_size;

impl Follow<'_> {
    /// What waits says a new conversation is wanted, unless this one is it already.
    pub(super) async fn anew_asked(&mut self) -> Option<Next> {
        let why = self.leads.pending(&self.slot.goal).await.anew?;
        self.anew(why).await
    }

    async fn anew(&mut self, why: Anew) -> Option<Next> {
        if self.is_turn_on {
            self.anew_after_turn = Some(why);
            return None;
        }
        Some(self.hand_over(why.cause(), false).await)
    }

    /// Reads how large the record grew without keeping the conversation waiting: the answer
    /// comes back as a command.
    pub(super) fn measure_record(&self) {
        let Some(daemon) = self.daemon() else {
            return;
        };
        let account = self.started.lead.account;
        let session = self.chat.session.clone();
        let slot = Arc::clone(&self.slot);
        tokio::spawn(async move {
            if let Some(bytes) = record_size::size(&daemon, account, &session).await {
                slot.send(Command::Measured { session, bytes });
            }
        });
    }

    pub(super) async fn measured(&mut self, session: &str, bytes: u64) -> Option<Next> {
        if session != self.chat.session {
            return None;
        }
        self.leads
            .note_record(&self.slot.goal, session, bytes)
            .await;
        if !record::is_too_large(bytes) || self.anew_after_turn.is_some() {
            return None;
        }
        tracing::info!(
            goal = self.slot.goal,
            bytes,
            "a goal's conversation grew too large; it goes on in a new one"
        );
        self.leads
            .change_pending(&self.slot.goal, |pending| {
                pending.anew = Some(Anew::TooLarge)
            })
            .await;
        self.anew(Anew::TooLarge).await
    }
}
