//! What a conversation tells of itself, by the names [`crate::conversation::Conversation`] uses.

use cm_chat_proto::desktop::DesktopRunningTask;
use cm_chat_proto::{ChatControls, ChatItem, ChatRef, Timestamp};

use super::{AgyConversation, Phase};
use crate::agy::{AgyEffects, AgyRefusal};
use crate::conversation::tasks::running_tasks;
use crate::conversation::{Log, SwitchReport, WantedSwitch};

impl AgyConversation {
    pub fn chat(&self) -> &ChatRef {
        &self.chat
    }

    pub fn log(&self) -> &Log {
        &self.log
    }

    pub fn title(&self) -> &str {
        &self.title
    }

    /// The folder it works in, as Linux names it.
    pub fn cwd(&self) -> &str {
        &self.setup.cwd
    }

    /// Its log has ended, with `Ended`.
    pub fn is_ended(&self) -> bool {
        matches!(self.phase, Phase::Ended(_))
    }

    /// Why `agy` did not open the conversation; none while it did, or may yet.
    pub fn refusal(&self) -> Option<AgyRefusal> {
        self.refusal.clone()
    }

    /// The subagents and commands still running, as the app's sidebar lists them
    /// (`chat.tasks`).
    pub fn running_tasks(&self) -> Vec<DesktopRunningTask> {
        running_tasks(self.tasks())
    }

    /// A turn ended and nobody has seen the conversation since.
    pub fn has_unseen_end(&self) -> bool {
        self.turn.has_unseen_end
    }

    /// `chat.seen`, and the status that says so.
    pub fn seen(&mut self, now: Timestamp) -> AgyEffects {
        self.now = now;
        self.turn.has_unseen_end = false;
        if !self.is_ended() {
            self.refresh();
        }
        self.take_effects()
    }

    /// Item `item` as memory holds it now, its whole text aside.
    pub fn item(&self, item: &str) -> Option<&ChatItem> {
        self.items.get(item).map(|entry| &entry.item)
    }

    /// Where a fork goes back to that is to end before the person's message `item`
    /// ([`crate::agy::AgyStart::Fork`]).
    pub fn reference_of(&self, item: &str) -> Option<&str> {
        self.items.get(item)?.reference.as_deref()
    }

    pub fn chat_controls(&self) -> ChatControls {
        self.controls.view()
    }

    /// The person chose to plan, which gave way for now, as nothing would guard it.
    pub fn has_plan_given_way(&self) -> bool {
        self.controls.has_given_way()
    }

    /// What to ask another conversation for, so that it runs on what this one does.
    pub fn own_choice(&self) -> WantedSwitch {
        self.controls.own_choice()
    }

    /// Whether the next turn is known to run on something else than `wanted`.
    pub fn differs_from(&self, wanted: &WantedSwitch) -> bool {
        self.controls.differs_from(wanted)
    }

    /// What the last switch asked for came to; none when none was.
    pub fn switch_report(&self) -> Option<&SwitchReport> {
        self.controls.switch_report()
    }

    /// The last switch asked for, while it waits, or where it came to nothing.
    pub fn unmet_switch(&self) -> Option<&SwitchReport> {
        self.controls.unmet_switch()
    }

    /// The switch as it failed after whoever asked was told that it waits; once.
    pub fn take_failed_switch(&mut self) -> Option<SwitchReport> {
        self.controls.take_failed_switch()
    }
}
