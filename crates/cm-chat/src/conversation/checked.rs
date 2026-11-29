//! A command checked outside the engine (a phone's, against the conversation's mode and the card
//! it answers) is carried out only while the conversation still stands as the check saw it. This
//! runs in the same step as carrying it out, so that nothing can change in between: a switch to a
//! mode that runs commands without asking, made at the computer just after the check, turns the
//! command away instead of letting it through.

use cm_chat_proto::{CardState, ChatAction, ItemBody};

use super::Conversation;
use super::effects::CommandRefused;
use super::input::Checked;

impl Conversation {
    pub(super) fn still_as_checked(
        &self,
        checked: &Checked,
        action: &ChatAction,
    ) -> Result<(), CommandRefused> {
        let controls = self.controls.view();
        let switching_to = controls
            .switching
            .as_ref()
            .and_then(|switching| switching.mode);
        if controls.mode != checked.mode || switching_to != checked.switching_to {
            return Err(CommandRefused::ModeChanged);
        }
        let (Some(expected), ChatAction::Answer { card, .. }) = (&checked.card, action) else {
            return Ok(());
        };
        // One no longer waiting answers how it stands, whatever it asked.
        let waiting = self
            .items
            .get(card)
            .and_then(|entry| match &entry.item.body {
                ItemBody::Card(current) if current.state == CardState::Pending => {
                    Some(&current.ask)
                }
                _ => None,
            });
        match waiting {
            Some(ask) if ask != expected => Err(CommandRefused::CardChanged),
            _ => Ok(()),
        }
    }
}
