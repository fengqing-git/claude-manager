//! What the service and the host are told of the conversation, brought up to date after every
//! input: its status, the desktop's panel, whether the host is at work, and `conversation.json`,
//! which a restart starts it again from.

use std::sync::Arc;

use cm_chat::agy::{AgyRefusal, AgyWaiting};
use cm_model::Provider;
use cm_proto::chat::{ConversationState, PermissionModeId, Timestamp};

use super::runner::AgyRunner;
use crate::chat::handle::{KeptMessages, RunnerEvent, RunnerStatus};
use crate::chat::persist::SavedConversation;
use crate::chat::runner::config::{LaunchChoice, LaunchStart, SavedMessage};

impl AgyRunner {
    pub(super) fn after_input(&mut self) {
        self.tell_switch();
        let shown = (self.conversation.desktop_revision(), self.lacks_tools);
        if self.desktop_shown != Some(shown) {
            self.desktop_shown = Some(shown);
            let _ = self.events.send(RunnerEvent::DesktopChanged);
        }
        self.refresh_status();
        self.refresh_saved();
        self.note_saying();
    }

    /// Whoever asked for a switch hears what came of it: it is in force from the next turn on,
    /// or waits for the turn that runs.
    fn tell_switch(&mut self) {
        if self.switch_waiters.is_empty() {
            return;
        }
        let Some(report) = self.conversation.switch_report().cloned() else {
            return;
        };
        let waiters = std::mem::take(&mut self.switch_waiters);
        let told = waiters
            .into_iter()
            .filter_map(|waiter| waiter.send(report.clone()).ok())
            .count();
        if told > 0 && !report.is_open() {
            // Told once is enough.
            let _ = self.conversation.take_failed_switch();
        }
    }

    pub(super) fn refresh_status(&mut self) {
        // Both change only with the desktop's revision: most inputs (streamed text) leave them.
        let revision = self.conversation.desktop_revision();
        let of_desktop = (self.tasks_shown != Some(revision)).then(|| {
            self.tasks_shown = Some(revision);
            let compacting_since = self.conversation.chat_desktop().compacting_since;
            (
                self.conversation.running_tasks(),
                compacting_since.is_some(),
            )
        });
        let status = RunnerStatus {
            host: self.host.id.clone(),
            // Also while no program runs: the next message starts one.
            is_linked: self.is_linked,
            stuck: None,
            asks_whose: false,
            last_words: self.conversation.refusal().and_then(words_of),
            is_compacting: match &of_desktop {
                Some((_, is_compacting)) => *is_compacting,
                None => self.status.borrow().is_compacting,
            },
            is_relaunching: false,
            is_cleared: false,
            chat: self.known_as.clone(),
            chain: self.chain.clone(),
            epoch: self.conversation.log().epoch().to_owned(),
            status: self.shown_status.clone(),
            but_for_own_card: self.conversation.state_but_for_own_card(),
            title: self.conversation.title().to_owned(),
            cwd: self.host.cwd.clone(),
            worktree: self.worktree(),
            parent: self.config.parent.clone(),
            origin: self.config.start.origin().map(str::to_owned),
            is_resumed: self.config.start.is_resumed(),
            // A rebuilt or continued conversation's first events go out before its unseen end
            // is handed back: it never shows seen meanwhile, which would make it end anew.
            is_unseen: self.conversation.has_unseen_end() || self.config.is_unseen,
            ended: self.ended,
            running: if self.ended.is_some() || self.is_done {
                self.goes_on_as()
            } else {
                self.runs_on()
            },
            refused: self.refused,
            kept: self.kept(),
            tasks: Vec::new(),
            updated_at: Timestamp::now(),
        };
        let tasks = of_desktop.map(|(tasks, _)| tasks);
        self.status.send_if_modified(|shown| {
            let was = std::mem::take(&mut shown.tasks);
            let is_listed_same = RunnerStatus {
                updated_at: shown.updated_at,
                ..status.clone()
            } == *shown;
            let are_tasks_changed = tasks.as_ref().is_some_and(|tasks| *tasks != was);
            let tasks = tasks.unwrap_or(was);
            if !is_listed_same {
                *shown = RunnerStatus { tasks, ..status };
                return true;
            }
            shown.tasks = tasks;
            are_tasks_changed
        });
    }

    /// What it runs on now, as a sub-session it starts is to.
    fn runs_on(&self) -> LaunchChoice {
        LaunchChoice {
            provider: Provider::Antigravity,
            mode: self.mode,
            model: self.picked_model.clone(),
            effort: self.effort.clone(),
            ..LaunchChoice::default()
        }
    }

    /// The same, for a rebuild and for whoever takes it up again: one that is to plan stays that,
    /// also after a while in which nothing would have guarded a plan.
    fn goes_on_as(&self) -> LaunchChoice {
        let to_plan = self.conversation.has_plan_given_way();
        LaunchChoice {
            mode: to_plan.then_some(PermissionModeId::Plan).or(self.mode),
            ..self.runs_on()
        }
    }

    fn kept(&self) -> Option<KeptMessages> {
        let limit = self.conversation.usage_limit()?;
        Some(KeptMessages {
            window: limit.window.clone(),
            resets_at: limit.resets_at,
            count: u32::try_from(self.conversation.waiting().len()).unwrap_or(u32::MAX),
        })
    }

    fn refresh_saved(&mut self) {
        let waiting = self.conversation.waiting();
        let host = Arc::clone(&self.host);
        self.images
            .keep_only(&host, &self.conversation.images_held());
        let mut saved = SavedConversation::new(&self.config);
        // A fork `agy` has not named has no name to keep; a new one goes by its stand-in.
        let is_unnamed_fork =
            self.is_stand_in && matches!(self.config.start, LaunchStart::Fork { .. });
        let now = (!is_unnamed_fork).then_some(&self.known_as);
        saved.chats = self
            .chain
            .iter()
            .chain(now)
            .map(|chat| chat.session.clone())
            .collect();
        // Ahead of what a restart kept and the engine does not have back yet.
        let saved_message = |AgyWaiting {
                                 message,
                                 is_handed,
                                 in_vain,
                             }| SavedMessage {
            images: self.images.saved(&message.images),
            key: message.key,
            text: message.text,
            is_held: message.is_held,
            is_handed,
            in_vain,
        };
        saved
            .queue
            .splice(..0, waiting.into_iter().map(saved_message));
        if let Some(limit) = self.conversation.usage_limit() {
            saved.limit = Some(limit.clone());
        }
        if let Some(switch) = self.conversation.unmet_switch()
            && switch.is_open()
        {
            saved.switch = Some(switch.clone());
        }
        let withdrawn = self.conversation.withdrawn(Timestamp::now());
        saved.withdrawn.extend(withdrawn);
        // `agy` keeps it from its first message on, and a fork from the start.
        let is_kept = self.conversation.has_run() && !self.is_stand_in;
        saved.resume = is_kept.then(|| self.known_as.session.clone());
        saved.last =
            (self.mode.is_some() || self.picked_model.is_some()).then(|| self.goes_on_as());
        saved.is_unseen = self.status.borrow().is_unseen;
        saved.title = self.conversation.title().to_owned();
        saved.ended_by = self.ended;
        saved.is_blank = matches!(self.config.start, LaunchStart::New { .. })
            && saved.resume.is_none()
            && self.title.first_words.is_none()
            && saved.queue.is_empty();
        let is_same = self.persisted.as_ref().is_some_and(|persisted| {
            SavedConversation {
                updated_at: persisted.updated_at,
                ..saved.clone()
            } == *persisted
        });
        if !is_same {
            self.persisted = Some(saved.clone());
            self.persister.save(saved);
        }
    }

    /// The host is not ended for being idle while a turn runs, a command in the background, what
    /// was said waits for a place or the person is asked something, though no line of the bridge says so.
    pub(super) fn tell_work(&mut self) {
        let is_live = !self.conversation.is_ended() && !self.is_done;
        self.host
            .set_plan_open(is_live && self.shown_status.need.is_some());
        let is_replying = self.shown_status.state == ConversationState::Replying;
        let is_working =
            is_replying || self.conversation.background_count() > 0 || self.place.is_some();
        if !(is_live && is_working) {
            self.working = None;
        } else if self.working.is_none() {
            self.working = self.host.hold();
        }
    }
}

/// What `agy` said as it did not open the conversation, for whoever goes by the words.
fn words_of(why: AgyRefusal) -> Option<String> {
    match why {
        AgyRefusal::Failed(words) | AgyRefusal::ModeRefused(words) => {
            Some(words).filter(|words| !words.is_empty())
        }
        AgyRefusal::SignedOut | AgyRefusal::Missing => None,
    }
}
