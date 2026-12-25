//! Notifications of 協作 as the subsystem's task sends them (remote.md, 協作的通知): the crew's
//! news goes through its policy, and each phone that may hear of one gets it at the pace's rate,
//! as things stand when it goes. A phone that shows the task or the goal is not told of it, and
//! 駕駛員's answer waits for the person to look away from the computer, as any finished turn does.
//! What needs the person may wait for the phone's Live Activity to ring first
//! (`actor/alerts.rs`).

use std::sync::Arc;

use cm_chat_proto::ChatRef;
use cm_remote::api::{NotificationKind, PhoneCapability};
use cm_remote::{PushMessage, PushTarget, PushTrigger};
use jiff::Timestamp;
use tokio::time::Instant;

use super::alerts::Outcome;
use super::push_prefs::prefs_of;
use super::{Actor, Internal, Secrets};
use crate::remote::push::crew::{News, Subject};
use crate::remote::push::crew_said::{
    about_task, chat_of, is_member, is_there, said_of, standing, trigger_of,
};
use crate::remote::push::{CrewPending, Held, Ringing, allow, collapse, crew_words};
use crate::remote::secrets::PhoneId;

impl Actor {
    pub(super) fn on_crew_news(&mut self, mut news: News) {
        let now = Instant::now();
        if let News::Told(told) = &mut news {
            self.live.alerts.restore(told);
            self.pushes.crew.restore(std::mem::take(told));
            self.take_up_owed();
        }
        self.pushes.crew.go_by(Timestamp::now());
        self.seed_crew(now);
        match news {
            News::Told(_) => return,
            News::Task(task) => {
                let settled = self.pushes.crew.task(&task, now);
                settled
                    .into_iter()
                    .for_each(|subject| self.withdraw_crew(subject, now));
            }
            News::Goal(goal) => {
                for subject in self.pushes.crew.goal(&goal, now) {
                    self.withdraw_crew(subject, now);
                }
            }
            News::Workers(workers) => {
                for subject in self.pushes.crew.workers(&workers, now) {
                    self.withdraw_crew(subject, now);
                }
            }
            News::ProjectRemoved(project) => {
                for subject in self.pushes.crew.project_removed(&project) {
                    self.withdraw_crew(subject, now);
                }
                self.keep_told_of_what_is_there();
            }
            News::Lineup(lineup) => {
                if let Some(subject) = self.pushes.crew.lineup(&lineup, now) {
                    self.withdraw_crew(subject, now);
                }
            }
            News::Inbox(inbox) => {
                for subject in self.pushes.crew.inbox(&inbox, now) {
                    self.withdraw_crew(subject, now);
                }
            }
            News::Alert(alert) => self.pushes.crew.alert(alert, now),
            News::Answered(goal) => {
                let goal = self
                    .shared
                    .crews
                    .view()
                    .and_then(|view| view.crew.goal_view(&goal));
                if let Ok(goal) = goal {
                    self.pushes.crew.answered(&goal.id, &goal.project, now);
                }
            }
            News::Lagged => self.look_at_crew(now),
        }
        self.poke_live();
    }

    /// What an earlier daemon left to ring for does so soon, once the pairings can be read.
    pub(super) fn take_up_owed(&mut self) {
        if matches!(self.secrets, Secrets::Failed) {
            return;
        }
        let mut alerts = std::mem::take(&mut self.live.alerts);
        let tag_of = |phone: PhoneId, subject: &Subject| {
            let is_paired = self.rows.contains_key(&phone);
            self.crew_tag(subject).filter(|_| is_paired)
        };
        alerts.take_up(tag_of, Instant::now());
        self.live.alerts = alerts;
    }

    /// Keeps what of 協作 phones were told, and are yet to be rung for, where that changed.
    pub(super) fn keep_crew_told(&mut self) {
        let owed = self.pushes.owed();
        let mut is_changed = owed != self.pushes.owed;
        is_changed |= self.pushes.crew.take_changed();
        is_changed |= self.live.alerts.take_changed();
        self.pushes.owed = owed;
        if is_changed {
            let mut told = self.pushes.crew.told();
            self.live.alerts.keep(&mut told);
            self.pushes
                .owed
                .iter()
                .for_each(|owed| owed.keep(&mut told));
            self.crew_told.keep(told);
        }
    }

    /// How the crew stood as the daemon started, once it was read.
    fn seed_crew(&mut self, now: Instant) {
        if self.pushes.crew.is_seeded() {
            return;
        }
        if let Ok(view) = self.shared.crews.view() {
            let (tasks, goals) = standing(&view);
            self.pushes.crew.seed(&tasks, &goals, now);
            self.keep_told_of_what_is_there();
        }
    }

    /// Of what was told, what is of tasks or goals that are over goes.
    fn keep_told_of_what_is_there(&mut self) {
        if let Ok(view) = self.shared.crews.view() {
            self.pushes
                .crew
                .keep_only(|subject| is_there(&view, subject));
        }
    }

    /// Events were missed: everything is looked at as it is.
    fn look_at_crew(&mut self, now: Instant) {
        let Ok(view) = self.shared.crews.view() else {
            return;
        };
        let (tasks, goals) = standing(&view);
        for subject in self.pushes.crew.missed(&tasks, &goals, now) {
            self.withdraw_crew(subject, now);
        }
        self.keep_told_of_what_is_there();
    }

    /// The person saw a conversation of 協作's: 駕駛員's answer, when it is a goal's.
    pub(super) fn on_crew_seen(&mut self, chat: &ChatRef) {
        let Ok(view) = self.shared.crews.view() else {
            return;
        };
        if let Some(goal) = view.crew.goal_of_session(&chat.session) {
            self.withdraw_crew(Subject::Reply(goal), Instant::now());
        }
    }

    pub(super) fn tick_crew(&mut self, now: Instant) {
        let due = self.pushes.crew.due(now);
        self.has_come_due(due.len(), now);
        for subject in due {
            self.notify_crew(&subject, now);
        }
    }

    fn crew_tag(&self, subject: &Subject) -> Option<String> {
        let pairings = self.pairings()?;
        Some(collapse::collapse_tag(
            pairings.collapse_salt.as_slice(),
            &pairings.computer_id,
            &subject.id(),
        ))
    }

    /// Whether a phone shows what `subject` is about in the foreground.
    pub(super) fn is_crew_shown(&self, subject: &Subject, chat: Option<&ChatRef>) -> bool {
        self.peers.iter().any(|(phone, peer)| {
            if !peer.is_connected() {
                return false;
            }
            let shown = self.shared.notes.visible(*phone);
            let is_chat = chat.is_some_and(|chat| {
                shown
                    .chat
                    .as_ref()
                    .is_some_and(|shown| shown.session == chat.session)
            });
            is_chat
                || match subject {
                    Subject::Task(id) => shown.task.as_ref() == Some(id),
                    Subject::Goal(id)
                    | Subject::Reply(id)
                    | Subject::Decision(id)
                    | Subject::Thread(id) => shown.goal.as_ref() == Some(id),
                    Subject::Worker(_) | Subject::Alert(_) => false,
                }
        })
    }

    fn notify_crew(&mut self, subject: &Subject, now: Instant) {
        let Ok(view) = self.shared.crews.view() else {
            return;
        };
        let chat = chat_of(&view, subject);
        if self.is_crew_shown(subject, chat.as_ref()) {
            return;
        }
        let is_held_back = match subject {
            Subject::Worker(worker) => !is_member(&view, worker),
            // What a turn came to waits for the person to look away; what needs them does not.
            Subject::Reply(_) => chat.as_ref().is_none_or(|chat| self.desk.is_watching(chat)),
            Subject::Task(_)
            | Subject::Goal(_)
            | Subject::Decision(_)
            | Subject::Thread(_)
            | Subject::Alert(_) => false,
        };
        if is_held_back {
            return;
        }
        let Some(tag) = self.crew_tag(subject) else {
            return;
        };
        // A member asks its next question once the last was answered, so that one does not wait
        // for its turn.
        let asked = match subject {
            Subject::Task(id) => view.crew.open_view(id).map(|task| about_task(&task)),
            _ => None,
        };
        for phone in self.push_phones() {
            if !self.wants_crew(phone, subject) {
                continue;
            }
            let held = Held::Crew(CrewPending {
                subject: subject.clone(),
                is_withdrawal: false,
                ringing: Ringing::default(),
            });
            let goes = self.pushes.throttle.offer(phone, tag.clone(), held, now);
            let next = asked
                .as_ref()
                .filter(|_| goes.is_none() && self.is_quick(phone));
            let goes = match next {
                Some(about) => self.pushes.next_question(phone, &tag, about, now),
                None => goes,
            };
            if let Some(held) = goes {
                self.push_held(phone, held);
            }
        }
    }

    fn wants_crew(&self, phone: PhoneId, subject: &Subject) -> bool {
        let kind = match subject {
            Subject::Reply(_) => NotificationKind::Finished,
            _ => NotificationKind::NeedsYou,
        };
        let Some(row) = self.rows.get(&phone) else {
            return false;
        };
        let prefs = self
            .shared
            .notes
            .prefs(phone)
            .unwrap_or_else(|| prefs_of(row));
        prefs.wants(kind) && self.capabilities(phone).contains(PhoneCapability::View)
    }

    /// Takes down what went out about `subject`, from the phones it went to only.
    fn withdraw_crew(&mut self, subject: Subject, now: Instant) {
        let Some(tag) = self.crew_tag(&subject) else {
            return;
        };
        let delivered = self.pushes.delivered.get(&tag).cloned().unwrap_or_default();
        let phones: Vec<PhoneId> = self.rows.keys().copied().collect();
        self.live.alerts.settled(&tag, now);
        for phone in phones {
            if self.is_quick(phone) {
                self.live.cards.clear(phone, &tag);
            }
            let has_push = self
                .rows
                .get(&phone)
                .is_some_and(|row| row.push_state != super::push::UNREGISTERED);
            if !delivered.contains_key(&phone) || !has_push {
                self.pushes.throttle.drop_held(phone, &tag);
                continue;
            }
            let held = Held::Crew(CrewPending {
                subject: subject.clone(),
                is_withdrawal: true,
                ringing: Ringing::default(),
            });
            if let Some(held) = self.pushes.throttle.offer(phone, tag.clone(), held, now) {
                self.push_held(phone, held);
            }
        }
    }

    /// 駕駛員's answer is read where its conversation stands now; the rest is known here.
    pub(super) fn push_crew_soon(&mut self, phone: PhoneId, pending: CrewPending) {
        let Subject::Reply(goal) = &pending.subject else {
            self.push_crew(phone, &pending, None);
            return;
        };
        let chat = self
            .shared
            .crews
            .view()
            .ok()
            .and_then(|view| view.crew.goal_view(goal).ok())
            .and_then(|goal| goal.chat);
        let Some(chat) = chat.filter(|_| !pending.is_withdrawal) else {
            self.push_crew(phone, &pending, None);
            return;
        };
        let chats = Arc::clone(&self.shared.chats);
        let internal = self.internal.clone();
        tokio::spawn(async move {
            let Some(state) = chats.current(&chat).await else {
                return;
            };
            let is_idle = state.status.state == cm_chat_proto::ConversationState::Idle;
            // Seen already; a turn after it begins as seen, whoever saw the one before.
            if is_idle && !state.status.is_unseen {
                return;
            }
            let _ = internal.send(Internal::CrewStood {
                phone,
                pending,
                line: state.last_line,
            });
        });
    }

    /// Builds, seals and sends one notification to `phone`, as things stand now.
    pub(super) fn push_crew(&mut self, phone: PhoneId, pending: &CrewPending, line: Option<&str>) {
        let Some(tag) = self.crew_tag(&pending.subject) else {
            return;
        };
        let outcome = self.tell_crew(phone, &tag, pending, line);
        self.settle_outcome(phone, &tag, &pending.ringing, outcome);
    }

    fn tell_crew(
        &mut self,
        phone: PhoneId,
        tag: &str,
        pending: &CrewPending,
        line: Option<&str>,
    ) -> Outcome {
        let was_delivered = self
            .pushes
            .delivered
            .get(tag)
            .is_some_and(|phones| phones.contains_key(&phone));
        // One the Live Activity was to ring for first: it was withdrawn as it was settled.
        let is_settled_apart = pending.ringing != Ringing::Unsettled;
        let said = match (pending.is_withdrawal, self.shared.crews.view()) {
            (false, Ok(view)) => said_of(&view, &pending.subject, line),
            (false, Err(_)) if is_settled_apart => return Outcome::Failed,
            _ => None,
        };
        if said.is_none() && (!was_delivered || is_settled_apart) {
            return Outcome::Nothing;
        }
        let Some(row) = self.rows.get(&phone) else {
            return Outcome::Nothing;
        };
        let Some(computer_id) = self.pairings().map(|pairings| pairings.computer_id) else {
            return Outcome::Failed;
        };
        let prefs = self
            .shared
            .notes
            .prefs(phone)
            .unwrap_or_else(|| prefs_of(row));
        let capabilities = self.capabilities(phone);
        let is_quick = self.is_quick(phone);
        let trigger = said.as_ref().map_or(PushTrigger::Withdraw, |said| {
            trigger_of(&pending.subject, said, &prefs.language, is_quick)
        });
        let alert_title = said.as_ref().and_then(|said| {
            said.alert
                .map(|alert| crew_words::alert_title(alert, &prefs.language, &said.title))
        });
        let title = said.as_ref().map_or("", |said| said.title.as_str());
        let whose = said.as_ref().map(|said| said.whose).unwrap_or_default();
        let target = PushTarget {
            computer: computer_id,
            account: whose.account,
            conversation: None,
            provider: self.provider_for(phone, whose.provider),
            title: alert_title.as_deref().unwrap_or(title),
            collapse_tag: tag,
            created_at_millis: u64::try_from(Timestamp::now().as_millisecond()).unwrap_or_default(),
            capabilities: &capabilities,
        };
        let computer = self.shared.machine.name();
        let own = said.as_ref().and_then(|said| said.own);
        let agent = said.as_ref().and_then(|said| said.agent);
        let built = PushMessage::build(trigger, &target, &prefs, |message, language| {
            crew_words::fallback(message, language, &computer, own, agent)
        });
        let mut message = match built {
            Ok(Some(message)) => message,
            Ok(None) => return Outcome::Nothing,
            Err(error) => {
                tracing::warn!(%error, "a notification of the crew could not be built");
                return Outcome::Failed;
            }
        };
        let asked = said.as_ref().and_then(|said| said.command.as_ref());
        if let Some(asked) = asked.filter(|_| is_quick) {
            allow::settle_command(&mut message, &asked.command);
        }
        let about = said.map(|said| said.about).unwrap_or_default();
        let will_tell = self.pushes.crew.will_tell(&pending.subject);
        let held = Held::Crew(pending.clone());
        self.deliver(phone, tag, held, message, about, will_tell)
    }
}
