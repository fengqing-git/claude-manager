//! A goal's conversation while a lead's Claude Code runs it: whether it got going, how each
//! turn ended (a usage limit or a sign-in moves it to the next lead at once), its tasks' news
//! once it is idle, the idle rule, archiving, and its lead leaving the role.
//!
//! Only a limit, a sign-in that ended, or the lead leaving its role or being paused moves the
//! goal to another lead. Its program ending because the account or the daemon stops, or for
//! no reason it says, leaves it idle on the same lead. The person's messages still waiting in
//! the conversation go along whenever it moves or stops (`pending`), and what the daemon put
//! in counts as taken only once Claude Code took it.

use std::sync::{Arc, Weak};

use cm_chat_proto::{ChatEventBody, ConversationState, ItemBody, TurnEndReason, notice};
use cm_proto::chat::{ChatRef, OpenChat};
use cm_proto::{
    ChatHostEndedBy, InstanceState, LEAD_ROLE, TeamGoalState, TeamHandoverCause, TeamMemberRef,
};
use jiff::Timestamp;
use tokio::sync::broadcast::error::RecvError;
use tokio::sync::{broadcast, mpsc, oneshot};
use tokio::time::Instant;

use super::limits::{self, Trouble};
use super::run::Command;
use super::start::{Handover, LEAD_KEY, NEWS_KEY, Sending, Sent, Started};
use super::{Slot, first, goals, menu, news, pending};
use crate::chat::handle::ClaudeStuck;
use crate::chat::runners::RunnerEvent;
use crate::daemon::Daemon;

/// How long after news went in another may go in before a turn took the first.
const NEWS_SPACING: std::time::Duration = std::time::Duration::from_secs(60);

pub(super) enum Next {
    /// Its program ended and nothing waits: idle until opened or woken.
    Idle,
    /// The next lead takes it.
    Switch(Handover),
    /// The server paused the chat engine: it waits, and its lead takes it up again after.
    Paused,
    /// Its lead's Claude Code could not get going: it waits until someone opens it again.
    NotReady {
        member: super::pick::Member,
        stuck: ClaudeStuck,
    },
    /// It ends for good.
    End,
}

struct Follow {
    daemon: Weak<Daemon>,
    slot: Arc<Slot>,
    started: Started,
    chat: ChatRef,
    went_live: bool,
    said_running: bool,
    is_turn_on: bool,
    last_error: Option<String>,
    last_activity: Instant,
    /// Archived during a turn: it ends once the turn does.
    close_after_turn: bool,
    /// The lead left its role or was paused during a turn: it moves once the turn ends.
    leave_after_turn: Option<TeamHandoverCause>,
    /// The server paused the chat engine during a turn: it ends once the turn does.
    pause_after_turn: bool,
    news_at: Option<Instant>,
    /// What the daemon put in that Claude Code did not take yet.
    sent: Vec<Sent>,
    menu: menu::MenuWatch,
}

fn is_turn(state: ConversationState) -> bool {
    matches!(
        state,
        ConversationState::Replying
            | ConversationState::NeedsApproval
            | ConversationState::NeedsAnswer
            | ConversationState::NeedsPlanReview
    )
}

/// The daemon's own messages, which are not the person speaking.
fn is_ours(text: &str) -> bool {
    text.starts_with(news::HEAD) || text.starts_with("[Lead ")
}

async fn subscribe(started: &Started) -> Option<broadcast::Receiver<RunnerEvent>> {
    let request = OpenChat {
        chat: started.live.chat(),
        epoch: None,
        after: None,
    };
    started
        .live
        .runner
        .open(request)
        .await
        .ok()
        .map(|opened| opened.events)
}

async fn recv(
    events: &mut Option<broadcast::Receiver<RunnerEvent>>,
) -> Result<RunnerEvent, RecvError> {
    match events {
        Some(events) => events.recv().await,
        None => std::future::pending().await,
    }
}

pub(super) async fn follow(
    daemon: &Weak<Daemon>,
    slot: &Arc<Slot>,
    started: Started,
    commands: &mut mpsc::UnboundedReceiver<Command>,
    settled: &mut Vec<oneshot::Sender<()>>,
) -> Next {
    let tick_every = daemon
        .upgrade()
        .map_or(super::TICK, |daemon| daemon.leads.timing().tick);
    let mut status = started.live.runner.status();
    let mut events = subscribe(&started).await;
    let chat = started.live.chat();
    let mut started = started;
    let sent = std::mem::take(&mut started.sent);
    let mut follow = Follow {
        daemon: Weak::clone(daemon),
        slot: Arc::clone(slot),
        started,
        chat,
        went_live: false,
        said_running: false,
        is_turn_on: false,
        last_error: None,
        last_activity: Instant::now(),
        close_after_turn: false,
        leave_after_turn: None,
        pause_after_turn: false,
        news_at: None,
        sent,
        menu: menu::MenuWatch::default(),
    };
    let live = Arc::clone(&follow.started.live);
    let finished = live.runner.finished();
    tokio::pin!(finished);
    let mut tick = tokio::time::interval(tick_every);
    tick.tick().await;
    for reply in settled.drain(..) {
        let _ = reply.send(());
    }
    let first = status.borrow_and_update().clone();
    if let Some(next) = follow.status_changed(&first).await {
        return next;
    }
    loop {
        tokio::select! {
            command = commands.recv() => {
                if let Some(next) = follow.command(command).await {
                    return next;
                }
            }
            changed = status.changed() => {
                if changed.is_err() {
                    return follow.ended_by_itself().await;
                }
                let now = status.borrow_and_update().clone();
                if let Some(next) = follow.status_changed(&now).await {
                    return next;
                }
            }
            received = recv(&mut events) => match received {
                Ok(RunnerEvent::Events { events: batch, .. }) => {
                    follow.last_activity = Instant::now();
                    for event in batch.iter() {
                        if let Some(next) = follow.event(&event.body).await {
                            return next;
                        }
                    }
                }
                Ok(_) => {}
                Err(RecvError::Lagged(_) | RecvError::Closed) => {
                    events = subscribe(&follow.started).await;
                }
            },
            () = &mut finished => return follow.ended_by_itself().await,
            _ = tick.tick() => {
                if let Some(next) = follow.look_over().await {
                    return next;
                }
            }
        }
    }
}

impl Follow {
    fn daemon(&self) -> Option<Arc<Daemon>> {
        self.daemon.upgrade()
    }

    fn handover(&self, cause: TeamHandoverCause, is_interrupted: bool) -> Handover {
        Handover {
            from: Some(self.started.member.clone()),
            cause: Some(cause),
            is_interrupted,
        }
    }

    /// The person's messages still waiting in the conversation go along with the goal: they
    /// go into its next conversation after the line it begins with.
    async fn carry_waiting(&self) {
        let Ok(waiting) = self.started.live.runner.waiting().await else {
            return;
        };
        let messages: Vec<String> = waiting
            .into_iter()
            .filter(|message| {
                !message.key.starts_with(LEAD_KEY) && !message.key.starts_with(NEWS_KEY)
            })
            .map(|message| message.text)
            .filter(|text| !text.trim().is_empty())
            .collect();
        if messages.is_empty() {
            return;
        }
        let Some(daemon) = self.daemon() else {
            return;
        };
        tracing::info!(
            goal = self.slot.goal,
            messages = messages.len(),
            "the person's waiting messages go along with a goal's conversation"
        );
        let folder = super::Leads::first_folder(&daemon);
        let goal = self.slot.goal.clone();
        let _ = tokio::task::spawn_blocking(move || {
            let mut kept = pending::read(&folder, &goal);
            kept.carry(messages);
            pending::keep(&folder, &goal, &kept);
        })
        .await;
    }

    /// What the daemon put in that has gone in (Enter was pressed on it): `first` and
    /// `pending` let go of it, and news counts as taken.
    async fn settle_sent(&mut self) {
        if self.sent.is_empty() {
            return;
        }
        let Ok(waiting) = self.started.live.runner.waiting().await else {
            return;
        };
        let (taken, left): (Vec<Sent>, Vec<Sent>) = std::mem::take(&mut self.sent)
            .into_iter()
            .partition(|sent| !waiting.iter().any(|message| message.key == sent.key));
        self.sent = left;
        if taken.is_empty() {
            return;
        }
        let Some(daemon) = self.daemon() else {
            return;
        };
        let mut texts = Vec::new();
        for sent in taken {
            match sent.what {
                Sending::First => {
                    let folder = super::Leads::first_folder(&daemon);
                    let goal = self.slot.goal.clone();
                    let _ =
                        tokio::task::spawn_blocking(move || first::forget(&folder, &goal)).await;
                }
                Sending::Pending(text) => texts.push(text),
                Sending::News(ids) => super::news_taken(&daemon, ids).await,
            }
        }
        if !texts.is_empty() {
            let folder = super::Leads::first_folder(&daemon);
            let goal = self.slot.goal.clone();
            let _ = tokio::task::spawn_blocking(move || {
                let mut kept = pending::read(&folder, &goal);
                let mut is_changed = false;
                for text in &texts {
                    is_changed |= kept.took(text);
                }
                if is_changed {
                    pending::keep(&folder, &goal, &kept);
                }
            })
            .await;
        }
    }

    /// Ends the run: its token, its program and its host go.
    async fn end(&self) {
        let Some(daemon) = self.daemon() else {
            return;
        };
        daemon.leads.grants.revoke(self.started.grant);
        daemon.chat.end_for_team(&self.started.live).await;
        {
            let mut shown = self.slot.shown();
            shown.chat = None;
            shown.host = None;
            shown.menu_since = None;
        }
        self.slot.set_running(None);
        daemon.leads.tell_running(&daemon);
    }

    async fn command(&mut self, command: Option<Command>) -> Option<Next> {
        match command {
            Some(Command::Open(reply)) => {
                if let Some(daemon) = self.daemon() {
                    daemon.leads.guard.reset(&self.slot.goal);
                }
                if let Some(reply) = reply {
                    let _ = reply.send(());
                }
                self.deliver().await;
                None
            }
            Some(Command::Archive) if self.is_turn_on => {
                self.close_after_turn = true;
                None
            }
            Some(Command::Archive) => {
                self.end().await;
                Some(Next::Idle)
            }
            Some(Command::News) => {
                self.deliver().await;
                None
            }
            Some(Command::Recheck) => self.recheck().await,
            Some(Command::End(reply)) => {
                self.end().await;
                let _ = reply.send(());
                Some(Next::End)
            }
            None => {
                self.end().await;
                Some(Next::End)
            }
        }
    }

    async fn status_changed(&mut self, now: &crate::chat::runners::RunnerStatus) -> Option<Next> {
        if now.ended.is_some() {
            return Some(self.ended_by_itself().await);
        }
        let daemon = self.daemon();
        menu::follow(
            daemon.as_deref(),
            &self.slot,
            &mut self.menu,
            now.status.need.as_ref(),
        )
        .await;
        let was_on = self.is_turn_on;
        self.is_turn_on = is_turn(now.status.state);
        if self.is_turn_on {
            self.last_activity = Instant::now();
            if !was_on {
                self.settle_sent().await;
            }
        }
        if now.chat != self.chat {
            self.renamed(now.chat.clone()).await;
        }
        if !self.said_running
            && !now.is_linked
            && let Some(stuck) = now.stuck
        {
            return Some(self.not_ready(stuck).await);
        }
        // Running once its plugin said `hello`: before that its Claude Code may wait in a
        // prompt nobody sees, such as the folder trust question.
        if !self.said_running && now.is_linked {
            self.went_live = true;
            self.said_running = true;
            if let Some(daemon) = self.daemon() {
                let _ = daemon
                    .leads
                    .change(&daemon, &self.slot.goal, |record| {
                        record.state = goals::state_name(TeamGoalState::Running).to_owned();
                        Ok(())
                    })
                    .await;
            }
        }
        if was_on && !self.is_turn_on {
            return self.turn_over().await;
        }
        None
    }

    /// Its Claude Code could not get going by itself (`chat::runner::lead_start`): the run
    /// ends, what waited goes along, and the goal waits until someone opens it again.
    async fn not_ready(&mut self, stuck: ClaudeStuck) -> Next {
        tracing::warn!(goal = self.slot.goal, instance = %self.started.member.id, ?stuck, "a goal's Claude Code did not get going; it waits until opened again");
        self.carry_waiting().await;
        self.end().await;
        Next::NotReady {
            member: self.started.member.clone(),
            stuck,
        }
    }

    /// `/clear` in the goal's conversation: the goal goes on as the new one.
    async fn renamed(&mut self, chat: ChatRef) {
        self.chat = chat.clone();
        self.started.session.clone_from(&chat.session);
        self.slot.shown().chat = Some(chat.clone());
        let Some(daemon) = self.daemon() else {
            return;
        };
        daemon
            .leads
            .grants
            .rename(self.started.grant, &chat.session);
        let _ = daemon
            .leads
            .change(&daemon, &self.slot.goal, |record| {
                record.session = Some(chat.session.clone());
                Ok(())
            })
            .await;
    }

    async fn event(&mut self, body: &ChatEventBody) -> Option<Next> {
        let ChatEventBody::ItemAdded { item } = body else {
            return None;
        };
        match &item.body {
            ItemBody::Notice { code, params } if code == notice::TURN_ERROR => {
                self.last_error = params.get(notice::DETAIL).cloned();
                None
            }
            ItemBody::TurnEnd { reason, .. } => {
                self.settle_sent().await;
                let error = self.last_error.take();
                let trouble = (*reason == TurnEndReason::Error)
                    .then(|| error.as_deref().and_then(limits::trouble))
                    .flatten();
                match trouble {
                    Some(trouble) => Some(self.ran_into(trouble, error.as_deref()).await),
                    // What waited for the turn's end happens now: the next turn may follow
                    // before the conversation is seen idle.
                    None if self.close_after_turn
                        || self.pause_after_turn
                        || self.leave_after_turn.is_some() =>
                    {
                        self.is_turn_on = false;
                        self.turn_over().await
                    }
                    // News waits for a turn that ended well, so none goes to a lead that cannot
                    // take it.
                    None => {
                        self.news_at = None;
                        self.deliver().await;
                        None
                    }
                }
            }
            ItemBody::User { text, .. } => {
                self.settle_sent().await;
                if !is_ours(text)
                    && let Some(daemon) = self.daemon()
                {
                    daemon.leads.guard.reset(&self.slot.goal);
                }
                None
            }
            _ => None,
        }
    }

    /// The lead reached a limit or its sign-in ended: the next lead takes the conversation
    /// over at once, the person being right there.
    async fn ran_into(&mut self, trouble: Trouble, said: Option<&str>) -> Next {
        let member = self.started.member.id;
        if let Some(daemon) = self.daemon() {
            let now = Timestamp::now();
            // Its own words first; else what the usage readings say.
            let until = said
                .filter(|_| matches!(trouble, Trouble::Limit(_)))
                .and_then(|said| limits::reset_of(said, now))
                .or_else(|| {
                    daemon
                        .team
                        .usage_of(member, now)
                        .into_iter()
                        .filter(|window| window.is_limited)
                        .map(|window| window.limited_until)
                        .max()
                });
            daemon.leads.book.ran_into(member, trouble, until, now);
        }
        tracing::info!(goal = self.slot.goal, instance = %member, cause = ?trouble.cause(), "a goal's lead cannot go on; the next one takes over");
        self.carry_waiting().await;
        self.end().await;
        Next::Switch(self.handover(trouble.cause(), true))
    }

    async fn turn_over(&mut self) -> Option<Next> {
        if self.close_after_turn {
            self.end().await;
            return Some(Next::Idle);
        }
        if self.pause_after_turn {
            self.carry_waiting().await;
            self.end().await;
            return Some(Next::Paused);
        }
        if let Some(cause) = self.leave_after_turn {
            self.carry_waiting().await;
            self.end().await;
            return Some(Next::Switch(self.handover(cause, false)));
        }
        self.news_at = None;
        None
    }

    /// Whether the account or the daemon stops: the program ends with it, which is no reason
    /// to move the goal.
    fn is_stopping(&self, daemon: &Daemon) -> bool {
        let tap = self.started.live.host.tap.subscribe().borrow().clone();
        let is_host_told = tap.is_account_stopping
            || matches!(
                tap.ended,
                Some(ChatHostEndedBy::InstanceStopping | ChatHostEndedBy::DaemonRestarted)
            );
        let is_account_going = daemon
            .instances
            .get(self.started.member.id)
            .is_some_and(|handle| {
                handle.with_status(|status| {
                    matches!(
                        status.state,
                        InstanceState::Stopping | InstanceState::Stopped | InstanceState::Deleting
                    )
                })
            });
        daemon.shutdown.is_cancelled() || is_host_told || is_account_going
    }

    /// The program ended without the daemon ending it. Only a sign-in that ended moves the
    /// goal on, and a program that never got going (its account could not run it); else it
    /// waits idle on this lead.
    async fn ended_by_itself(&mut self) -> Next {
        let was_on = self.is_turn_on;
        let member = self.started.member.id;
        let Some(daemon) = self.daemon() else {
            self.end().await;
            return Next::End;
        };
        self.carry_waiting().await;
        self.end().await;
        if self.is_stopping(&daemon) {
            tracing::info!(goal = self.slot.goal, instance = %member, "a goal's conversation ended with its account or the daemon; it waits on its lead");
            return Next::Idle;
        }
        let is_signed_out = daemon
            .instances
            .get(member)
            .is_some_and(|handle| handle.with_status(|status| status.sign_in_ended));
        if is_signed_out {
            return Next::Switch(self.handover(TeamHandoverCause::SignInEnded, was_on));
        }
        if !self.went_live {
            let now = Timestamp::now();
            daemon.leads.book.keep_away(
                member,
                now.checked_add(limits::UNAVAILABLE_AWAY).unwrap_or(now),
                TeamHandoverCause::Unavailable,
            );
            tracing::warn!(goal = self.slot.goal, instance = %member, "a goal's conversation ended before it got going");
            return Next::Switch(self.handover(TeamHandoverCause::Unavailable, false));
        }
        if was_on {
            tracing::warn!(goal = self.slot.goal, instance = %member, "a goal's conversation ended during a turn; it waits on its lead");
        }
        Next::Idle
    }

    /// Whether its lead may still run it, and whether the server lets anything run.
    async fn recheck(&mut self) -> Option<Next> {
        let daemon = self.daemon()?;
        if super::engine_paused(&daemon).is_some() {
            if self.is_turn_on {
                self.pause_after_turn = true;
                return None;
            }
            tracing::info!(
                goal = self.slot.goal,
                "the server paused the chat engine; a goal's conversation ends"
            );
            self.carry_waiting().await;
            self.end().await;
            return Some(Next::Paused);
        }
        self.pause_after_turn = false;
        let Some(team) = daemon.teams.get(&self.slot.team) else {
            self.end().await;
            return Some(Next::End);
        };
        let member = self.started.member.id;
        let is_member = team
            .roles
            .iter()
            .find(|role| role.id == LEAD_ROLE)
            .is_some_and(|role| {
                role.members
                    .iter()
                    .any(|found| found.worker == TeamMemberRef::Account(member))
            });
        let is_held = crate::teams::data::holds(&daemon.store)
            .await
            .unwrap_or_default()
            .contains(&TeamMemberRef::Account(member));
        let is_signed_out = daemon
            .instances
            .get(member)
            .is_none_or(|handle| handle.with_status(|status| status.sign_in_ended));
        let cause = if !is_member {
            TeamHandoverCause::MemberRemoved
        } else if is_held {
            TeamHandoverCause::MemberHeld
        } else if is_signed_out {
            TeamHandoverCause::SignInEnded
        } else {
            return None;
        };
        if self.is_turn_on && cause != TeamHandoverCause::SignInEnded {
            self.leave_after_turn = Some(cause);
            return None;
        }
        tracing::info!(goal = self.slot.goal, instance = %member, ?cause, "a goal's lead may not run it any more");
        let was_on = self.is_turn_on;
        self.carry_waiting().await;
        self.end().await;
        Some(Next::Switch(self.handover(cause, was_on)))
    }

    /// The idle rule, news that waits, and whether the lead may stay.
    async fn look_over(&mut self) -> Option<Next> {
        if let Some(next) = self.recheck().await {
            return Some(next);
        }
        self.settle_sent().await;
        self.deliver().await;
        let daemon = self.daemon()?;
        menu::look_over(&daemon, &self.slot, &self.menu).await;
        let idle = daemon.leads.timing().idle;
        if self.is_turn_on || !self.went_live || self.close_after_turn {
            return None;
        }
        let now = Instant::now();
        if now.saturating_duration_since(self.last_activity) < idle {
            return None;
        }
        let unwatched = daemon
            .chat
            .watchers
            .unwatched_since(&self.chat, self.last_activity)?;
        if now.saturating_duration_since(unwatched) < idle {
            return None;
        }
        let is_queue_empty = self
            .started
            .live
            .runner
            .waiting()
            .await
            .is_ok_and(|waiting| waiting.is_empty());
        if !is_queue_empty || !self.news(&daemon).await.is_empty() {
            return None;
        }
        tracing::info!(
            goal = self.slot.goal,
            "a goal's conversation was idle long enough; its program ends"
        );
        self.end().await;
        Some(Next::Idle)
    }

    /// The news waiting for this goal: for its conversation now, and for those it ran before,
    /// whose tasks are its tasks too.
    async fn news(&self, daemon: &Daemon) -> Vec<cm_proto::TeamNotification> {
        let mut sessions = daemon.leads.owned.sessions_of(&self.slot.goal);
        sessions.push(self.chat.session.clone());
        super::waiting_news(daemon)
            .await
            .into_iter()
            .filter(|note| {
                note.conversation
                    .as_ref()
                    .is_some_and(|conversation| sessions.contains(conversation))
            })
            .collect()
    }

    /// Sends the news that waits, once the conversation is idle.
    async fn deliver(&mut self) {
        if !self.went_live
            || self.is_turn_on
            || self.close_after_turn
            || self.leave_after_turn.is_some()
            || self.pause_after_turn
        {
            return;
        }
        if self.news_at.is_some_and(|at| at.elapsed() < NEWS_SPACING) {
            return;
        }
        // News that went into the queue counts once Claude Code took it.
        if self
            .sent
            .iter()
            .any(|sent| matches!(sent.what, Sending::News(_)))
        {
            return;
        }
        let Some(daemon) = self.daemon() else {
            return;
        };
        if super::engine_paused(&daemon).is_some() {
            return;
        }
        let state = self.started.live.runner.status().borrow().status.state;
        if state != ConversationState::Idle {
            return;
        }
        if !daemon.leads.guard.allows(&self.slot.goal, Instant::now()) {
            return;
        }
        let notes = self.news(&daemon).await;
        if notes.is_empty() {
            return;
        }
        let is_queue_empty = self
            .started
            .live
            .runner
            .waiting()
            .await
            .is_ok_and(|waiting| waiting.is_empty());
        if !is_queue_empty {
            return;
        }
        let (count, text) = news::message(&notes, Timestamp::now());
        let key = super::start::key(NEWS_KEY);
        match daemon
            .chat
            .send_as_daemon(&self.started.live, key.clone(), text)
            .await
        {
            Ok(_) => {
                let ids: Vec<u64> = notes.iter().take(count).map(|note| note.id).collect();
                self.sent.push(Sent {
                    key,
                    what: Sending::News(ids),
                });
                daemon.leads.guard.started(&self.slot.goal, Instant::now());
                self.news_at = Some(Instant::now());
                tracing::info!(
                    goal = self.slot.goal,
                    notes = count,
                    "sent a goal's conversation its tasks' news"
                );
            }
            Err(error) => {
                tracing::warn!(goal = self.slot.goal, code = %error.code, "a goal's conversation did not take its tasks' news");
            }
        }
    }
}
