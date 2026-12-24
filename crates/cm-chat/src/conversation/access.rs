//! What a conversation tells of itself, and the few ways its state changes that the desktop's
//! revision must hear of.

use cm_chat_proto::{ChatControls, ChatRef, Timestamp};

use super::tasks::Tasks;
use super::{Attention, Conversation, Desktop, Effects, Log, Phase, Task};

impl Conversation {
    pub fn chat(&self) -> &ChatRef {
        &self.chat
    }

    pub fn log(&self) -> &Log {
        &self.log
    }

    pub fn title(&self) -> &str {
        &self.title
    }

    /// Its log has ended: with `Ended`, or with `Cleared` when another conversation went on.
    pub fn is_ended(&self) -> bool {
        matches!(self.phase, Phase::Ended(_) | Phase::Cleared)
    }

    /// Background tasks and subagents, for the desktop's panel. After `/clear`, until the
    /// conversation that goes on is named, they are already its own.
    pub fn tasks(&self) -> &[Task] {
        match &self.successor {
            Some(successor) => successor.tasks(),
            None => self.tasks.list(),
        }
    }

    /// The tasks still running, as the app's sidebar lists them (`chat.tasks`).
    pub fn running_tasks(&self) -> Vec<cm_chat_proto::desktop::DesktopRunningTask> {
        super::tasks::running_tasks(self.tasks())
    }

    /// What only the desktop shows, as the session last said; [`Conversation::chat_desktop`]
    /// gives it as the contract does. After `/clear` it is already the next conversation's, as
    /// [`Conversation::tasks`].
    pub fn desktop(&self) -> &Desktop {
        match &self.successor {
            Some(successor) => successor.desktop(),
            None => &self.desktop,
        }
    }

    /// `/clear` ran and the conversation that goes on has no session id yet.
    pub fn is_clearing(&self) -> bool {
        self.successor.is_some()
    }

    /// `/clear` ran and nothing was said since, also once its `claude` ended after that: the
    /// person left this conversation.
    pub fn is_cleared(&self) -> bool {
        self.is_cleared
    }

    /// Counts up whenever [`Conversation::chat_desktop`] may give something new: the service
    /// builds and sends it only when this moved since it last sent.
    pub fn desktop_revision(&self) -> u64 {
        match &self.successor {
            Some(successor) => self
                .desktop_revision
                .wrapping_add(successor.desktop_revision()),
            None => self.desktop_revision,
        }
    }

    /// A turn ended and nobody has seen the conversation since.
    pub fn has_unseen_end(&self) -> bool {
        match &self.successor {
            Some(successor) => successor.has_unseen_end(),
            None => self.turn.has_unseen_end,
        }
    }

    /// The person saw the conversation since its last turn ended. The status says so with
    /// whatever comes next; [`Conversation::seen`] tells the viewers at once.
    pub fn mark_seen(&mut self) {
        match &mut self.successor {
            Some(successor) => successor.mark_seen(),
            None => self.turn.has_unseen_end = false,
        }
    }

    /// `chat.seen`: [`Conversation::mark_seen`], and the status that says so.
    pub fn seen(&mut self, now: Timestamp) -> Effects {
        self.now = now;
        if let Some(successor) = &mut self.successor {
            // Its log is handed out once it is named, as `forward` does.
            let theirs = successor.seen(now);
            let mut effects = self.take_effects();
            effects.requests.extend(theirs.requests);
            return effects;
        }
        self.turn.has_unseen_end = false;
        self.refresh();
        self.take_effects()
    }

    /// Items memory holds now, at most [`cm_chat_proto::limits::KEPT_ITEMS`] and the cards
    /// still waiting.
    pub fn item_count(&self) -> usize {
        self.items.len()
    }

    /// The model as this conversation named it to the CLI, in that spelling, or as the CLI names
    /// the one the person chose in the terminal since: what a `claude` that goes on with it, or
    /// with a conversation started from it, starts on.
    pub fn picked_model(&self) -> Option<&str> {
        match &self.successor {
            Some(successor) => successor.picked_model(),
            None => {
                let controls = &self.controls;
                let picked = controls.picked_model.as_deref();
                picked.or(controls.terminal_model.as_deref())
            }
        }
    }

    /// The mode, the model and the effort now, and what may be picked of them; after `/clear`
    /// already the next conversation's, as [`Conversation::picked_model`].
    pub fn chat_controls(&self) -> ChatControls {
        match &self.successor {
            Some(successor) => successor.chat_controls(),
            None => self.controls.view(),
        }
    }

    /// The id the session file gives a person's message, once it is there.
    pub fn reference_of(&self, item: &str) -> Option<&str> {
        self.items.get(item)?.reference.as_deref()
    }

    /// Item `item` as memory holds it now, its whole text aside.
    pub fn item(&self, item: &str) -> Option<&cm_chat_proto::ChatItem> {
        self.items.get(item).map(|entry| &entry.item)
    }

    pub(super) fn is_active(&self) -> bool {
        self.phase == Phase::Active
    }

    /// Whether the plugin said `hello`: its `claude` got going. A `/clear`'s successor runs in
    /// the same `claude`.
    pub fn has_hello(&self) -> bool {
        self.has_hello
    }

    /// A turn runs, a prompt handed over has not started one, a message is going in, or the CLI
    /// compacts the conversation.
    pub(super) fn is_busy(&self) -> bool {
        self.turn.is_running
            || self.turn.is_awaiting
            || self.delivery.is_going()
            || self.reach.compacting_since().is_some()
    }

    pub(super) fn desktop_mut(&mut self) -> &mut Desktop {
        self.desktop_revision += 1;
        &mut self.desktop
    }

    pub(super) fn tasks_mut(&mut self) -> &mut Tasks {
        self.desktop_revision += 1;
        self.tasks.is_changed = true;
        &mut self.tasks
    }

    pub(super) fn set_attention(&mut self, attention: Option<Attention>) {
        if self.attention != attention {
            self.desktop_revision += 1;
            self.attention = attention;
        }
    }
}
