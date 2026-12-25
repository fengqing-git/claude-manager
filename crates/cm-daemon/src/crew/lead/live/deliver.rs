//! What goes into a goal's conversation and when it counts as taken. The person's messages go in
//! as soon as the conversation runs, also in the middle of a turn, where Claude Code reads them
//! at its next step; news goes in as the core lets it, in the middle of a turn only what cannot
//! wait or what waited its project's whole gap (`crew::news`), after the person's words. The
//! engine says when Claude Code took it (`cm_chat::conversation`, `reach`). What goes in while
//! no turn runs counts once Claude Code began a turn on it. One message of news is on its way at
//! a time: what comes meanwhile goes next.

use std::sync::Arc;

use cm_chat::conversation::WaitingMessage;
use jiff::Timestamp;
use tokio::time::Instant;

use super::super::files::{self, Kind};
use super::super::pending::{Queued, What};
use super::super::pictures;
use super::super::prompt;
use super::super::sending::{LEAD_KEY, NEWS_KEY, Sending, Sent, key};
use super::entered::Row;
use super::{Follow, Next, is_turn};
use crate::crew::engine::without_pictures;
use crate::crew::lead_port::LeadNews;
use crate::daemon::Daemon;

impl Follow<'_> {
    /// A message came into the conversation: what is neither the daemon's own nor raised by
    /// itself is the person speaking. It is read at `at`, however late it is handled.
    pub(super) async fn saw(&mut self, row: &Row<'_>, at: Timestamp) {
        self.settle_shown().await;
        let Some(said) = self.entered.persons_in(row, at) else {
            return;
        };
        self.leads.let_news(&self.slot.goal).await;
        // Told again only in a new conversation, which has none of the pictures.
        let words = without_pictures(&said.words, row.pictures());
        if !words.is_empty() {
            self.heard_meanwhile(&words);
            self.unanswered.push(words);
        }
        self.is_person_heard = true;
        self.leads.core.person_spoke(&self.slot.goal, said.at);
        self.deliver().await;
    }

    pub(super) fn went_in(&mut self, sent: Sent) {
        self.entered.note(&sent);
        self.sent.push(sent);
    }

    /// The turn was stopped. With words of the person's on their way it was for them; else news
    /// waits from now on.
    pub(super) async fn stopped(&mut self) {
        let waiting = self.started.live.runner.waiting().await.unwrap_or_default();
        if waiting
            .iter()
            .all(|message| message.key.starts_with(NEWS_KEY))
        {
            self.forget_heard();
            self.leads.hold_news(&self.slot.goal).await;
        }
    }

    /// The daemon's news the conversation still holds comes back out: it is told anew. With
    /// `is_all`, so does what else the daemon had to say.
    pub(super) async fn take_news_back(&mut self, is_all: bool) {
        let Some(daemon) = self.daemon() else {
            return;
        };
        let mut left = Vec::new();
        for sent in std::mem::take(&mut self.sent) {
            let ids = match &sent.what {
                Sending::News(ids) if is_all || !ids.is_empty() => ids,
                _ => {
                    left.push(sent);
                    continue;
                }
            };
            let (live, held) = (&self.started.live, sent.key.clone());
            let taken_out = daemon.chat.unqueue_as_daemon(live, key(LEAD_KEY), held);
            if taken_out.await.is_ok() {
                self.leads.guard.came_back(&self.slot.goal, ids);
            } else {
                left.push(sent);
            }
        }
        self.sent = left;
    }

    /// What the daemon put in that Claude Code took: the files let go of it, and news counts as
    /// told. What the conversation no longer holds is taken only while a turn runs, or once one
    /// began or ended (`settle_begun`): an Enter while no turn ran lets go of it before Claude Code
    /// began on it, and a program that ends in between leaves it for the next take-up, one that
    /// breaks off for when it is back (`broke_off`). Whether any was found lost.
    pub(super) async fn settle_sent(&mut self) -> bool {
        self.settle(false).await
    }

    /// The same once a turn began or ended, or none comes any more.
    pub(super) async fn settle_begun(&mut self) {
        self.awaits_turn = false;
        self.settle(true).await;
    }

    /// The same at a row of the conversation, which may come seconds before its turn.
    async fn settle_shown(&mut self) {
        self.awaits_turn = !self.sent.is_empty();
        self.settle(false).await;
    }

    /// Whether a turn runs, not only a message on its way to begin one.
    pub(super) fn has_turn(&self) -> bool {
        let status = self.started.live.runner.status();
        status.borrow().status.turn_started_at.is_some()
    }

    async fn settle(&mut self, has_begun: bool) -> bool {
        if self.sent.is_empty() {
            return false;
        }
        let Ok(waiting) = self.started.live.runner.waiting().await else {
            return false;
        };
        let (read, is_lost) = self.settle_doubts(&waiting).await;
        // Read after that: where its program just broke off, the next one answered, and the turn
        // is gone.
        let counts = has_begun || self.has_turn();
        self.awaits_turn &= !counts;
        let (taken, left): (Vec<Sent>, Vec<Sent>) = std::mem::take(&mut self.sent)
            .into_iter()
            .partition(|sent| {
                let is_waiting = waiting.iter().any(|message| message.key == sent.key);
                counts && !sent.is_in_doubt && !is_waiting
            });
        self.sent = left;
        let mut kept = Vec::new();
        for sent in read.into_iter().chain(taken) {
            match sent.what {
                Sending::Kept(what) => kept.push(what),
                Sending::News(ids) => self.leads.core.told(&self.slot.goal, ids).await,
            }
        }
        if kept.contains(&What::First) {
            let (folder, goal) = (self.leads.folder.clone(), self.slot.goal.clone());
            let _ = tokio::task::spawn_blocking(move || {
                files::forget(&folder, &goal, Kind::First);
            })
            .await;
        }
        if !kept.is_empty() {
            self.leads
                .change_pending(&self.slot.goal, move |pending| {
                    for what in &kept {
                        pending.took(what);
                    }
                })
                .await;
        }
        if self.leads.guard.is_held(&self.slot.goal) {
            self.take_news_back(true).await;
        }
        is_lost
    }

    /// The person's messages still waiting in the conversation go along with the goal: they
    /// go into its next conversation after the line it begins with.
    pub(super) async fn carry_waiting(&self) {
        let Ok(waiting) = self.started.live.runner.waiting().await else {
            return;
        };
        let messages: Vec<WaitingMessage> = waiting
            .into_iter()
            .filter(|message| {
                !message.key.starts_with(LEAD_KEY) && !message.key.starts_with(NEWS_KEY)
            })
            .filter(|message| !message.text.trim().is_empty() || !message.images.is_empty())
            .collect();
        if messages.is_empty() {
            return;
        }
        let messages = self.with_pictures(messages).await;
        tracing::info!(
            goal = self.slot.goal,
            messages = messages.len(),
            "the person's waiting messages go along with a goal's conversation"
        );
        self.leads
            .change_pending(&self.slot.goal, move |pending| pending.carry(messages))
            .await;
    }

    /// The messages with their pictures kept, as far as they are still there.
    async fn with_pictures(&self, messages: Vec<WaitingMessage>) -> Vec<Queued> {
        let daemon = self.daemon();
        let found = |id: &str| {
            let (_, bytes) = daemon
                .as_ref()?
                .chat
                .images
                .delivered_bytes(self.chat.instance, id)?;
            Some(bytes)
        };
        let carried: Vec<(Queued, Vec<Arc<Vec<u8>>>)> = messages
            .into_iter()
            .map(|message| {
                let bytes: Vec<_> = message
                    .images
                    .iter()
                    .filter_map(|image| found(&image.id))
                    .collect();
                let mut queued = Queued::new(message.key, message.text);
                queued.pictures.lost = message.images.len() - bytes.len();
                (queued, bytes)
            })
            .collect();
        let (folder, goal) = (self.leads.folder.clone(), self.slot.goal.clone());
        tokio::task::spawn_blocking(move || {
            let keep = |(mut queued, bytes): (Queued, Vec<Arc<Vec<u8>>>)| {
                let count = bytes.len();
                match pictures::keep(&folder, &goal, &bytes) {
                    Ok(Some(ids)) => queued.pictures.ids = ids,
                    _ => queued.pictures.lost += count,
                }
                queued
            };
            carried.into_iter().map(keep).collect()
        })
        .await
        .unwrap_or_default()
    }

    /// What is on its way into the conversation is shown there.
    pub(super) async fn tell_waiting(&self) {
        let going: Vec<&What> = self.sent.iter().filter_map(Sent::kept).collect();
        self.leads.tell_waiting(&self.slot.goal, &going).await;
    }

    /// Sends what waits for the goal at once: the person's messages and what a take-up could not
    /// put in, then its tasks' news as far as it goes in now.
    pub(super) async fn deliver(&mut self) {
        let state = self.started.live.runner.status().borrow().status.state;
        self.deliver_when(is_turn(state)).await;
    }

    /// As a turn ends, before the conversation is seen idle: the news that goes in between
    /// turns, as one.
    pub(super) async fn deliver_after_turn(&mut self) {
        self.deliver_when(false).await;
    }

    async fn deliver_when(&mut self, is_turn_on: bool) {
        // Nothing goes into a conversation that is about to be left.
        let is_leaving = self.leave_after_turn.is_some() || self.anew_after_turn.is_some();
        if !self.went_live || self.close_after_turn || is_leaving {
            return;
        }
        let Some(daemon) = self.daemon() else {
            return;
        };
        let goes_along = self.is_person_heard || self.has_news();
        self.deliver_kept(&daemon, goes_along).await;
        // News and open items wait for the lead that takes over, or for its program to be back.
        if self.is_handing_over() || self.is_away() {
            return;
        }
        self.give_open_items(&daemon, is_turn_on).await;
        if self.leads.core.is_paused() {
            return;
        }
        let may_go_on = self.again.goes_first && !is_turn_on && !self.is_turn_on;
        if may_go_on && self.news_to_tell(is_turn_on).is_some() {
            self.go_on().await;
        }
        // What a take-up began with goes in first.
        let is_opening = self.turns_ended == 0 && !is_turn_on && !self.sent.is_empty();
        let is_telling = self
            .sent
            .iter()
            .any(|sent| matches!(sent.what, Sending::News(_)));
        if !is_opening && !is_telling {
            self.deliver_news(&daemon, is_turn_on).await;
        }
    }

    /// News that may wake the goal waits to be told, now or at its pace.
    fn has_news(&self) -> bool {
        // Paused or stopped, it waits.
        !self.leads.core.is_paused()
            && !self.leads.guard.is_held(&self.slot.goal)
            && self
                .leads
                .core
                .news(&self.slot.goal)
                .is_some_and(|news| news.wakes)
    }

    /// Sends what is kept for the goal that is not on its way in already.
    async fn deliver_kept(&mut self, daemon: &Daemon, goes_along: bool) {
        let (first, kept) = self.leads.kept(&self.slot.goal).await;
        for waiting in kept.waiting(first, goes_along) {
            if self
                .sent
                .iter()
                .any(|sent| sent.kept() == Some(&waiting.what))
            {
                continue;
            }
            let (goal, lead) = (&self.slot.goal, self.started.lead.provider);
            let put = self
                .leads
                .put_in(daemon, goal, lead, &self.started.live, waiting);
            match put.await {
                Ok(sent) => self.went_in(sent),
                Err(error) => {
                    tracing::warn!(goal = self.slot.goal, code = %error.code, "a goal's conversation did not take what waited for it; it waits");
                    break;
                }
            }
        }
        self.tell_waiting().await;
    }

    /// The news that goes in now, if any.
    fn news_to_tell(&self, is_turn_on: bool) -> Option<LeadNews> {
        let (goal, guard) = (&self.slot.goal, &self.leads.guard);
        let news = self.leads.core.news_now(goal, is_turn_on)?;
        let is_wanted = !news.ids.is_empty() && (news.wakes || self.is_person_heard);
        let is_held = guard.is_held(goal) || !guard.allows(goal, &news.ids, Instant::now());
        (is_wanted && !is_held).then_some(news)
    }

    async fn deliver_news(&mut self, daemon: &Daemon, is_turn_on: bool) {
        let goal = &self.slot.goal;
        let Some(news) = self.news_to_tell(is_turn_on) else {
            return;
        };
        let key = key(NEWS_KEY);
        let text = prompt::inert(&news.text);
        let taken = daemon
            .chat
            .tell_as_daemon(&self.started.live, key.clone(), text.clone(), Vec::new())
            .await;
        if let Err(error) = taken {
            tracing::warn!(goal, code = %error.code, "a goal's conversation did not take its tasks' news; it waits");
            return;
        }
        self.leads.guard.sent(goal, &news.ids, Instant::now());
        tracing::info!(
            goal,
            news = news.ids.len(),
            is_turn_on,
            "sent a goal's conversation its tasks' news"
        );
        self.went_in(Sent::new(key, text, Sending::News(news.ids)));
    }

    /// The idle rule, news that waits, and whether the lead may stay.
    pub(super) async fn look_over(&mut self) -> Option<Next> {
        if let Some(next) = self.recheck().await {
            return Some(next);
        }
        self.settle_sent().await;
        self.deliver().await;
        self.leads.look_at_menu(&self.slot, &self.menu).await;
        if let Some(next) = self.plan_ahead().await {
            return Some(next);
        }
        let daemon = self.daemon()?;
        let idle = self.leads.timing().idle;
        // A switch planned ahead keeps it running until it is made, and a turn to go on with
        // until it is told to, however long a pause lasts.
        let is_kept = self.planned.is_some() || self.again.at.is_some();
        if self.is_turn_on || !self.went_live || self.close_after_turn || is_kept {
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
        if !is_queue_empty || self.has_news() || self.leads.core.has_running_work(&self.slot.goal) {
            return None;
        }
        tracing::info!(
            goal = self.slot.goal,
            "a goal's conversation was idle long enough; its program ends"
        );
        self.end().await;
        Some(Next::Idle)
    }
}
