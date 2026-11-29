//! Which conversation a task belongs to, as the daemon itself can tell
//! (`docs/delegation.md`〈父對話〉): the Claude Code process that called a team tool says its
//! pid and the session it started with (`cm-mcp connect`); the session it is in now is the one
//! Claude Code registers for that pid (`~/.claude/sessions/<pid>.json`, which follows
//! `/clear`). A subagent calls through the same process, so its tasks belong to the
//! conversation it works for. Tasks still without one are looked for in the main account's
//! transcripts once its Linux runs (`backfill`); the app naming one (`team.adopt`) is the last
//! resort.

use std::collections::HashMap;
use std::sync::{Arc, Mutex, PoisonError};
use std::time::Duration;

use cm_model::InstanceId;
use cm_proto::{InstanceState, TeamJob};
use tokio::time::Instant;

use crate::team::Team;
use crate::team::delegate::Caller;

/// Longest a look at the caller's registrations may take; past it, the session it started with.
const REGISTRATION_LIMIT: Duration = Duration::from_secs(3);
/// How long what a connection's conversation was stays good for calls that are not delegate.
const SEEN_FOR: Duration = Duration::from_secs(15);
/// Tasks looked for in one pass, and how far back.
const BACKFILL_JOBS: usize = 64;
const BACKFILL_DAYS: i64 = 60;
/// How soon a main account's transcripts are searched again for the same tasks.
const BACKFILL_AGAIN: Duration = Duration::from_secs(30 * 60);

/// Where a task's conversation came from, for the log.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Source {
    /// Claude Code's registration of the calling process.
    Registration,
    /// The session the calling process started with.
    Start,
    /// The transcript that holds the delegate call.
    Transcript,
}

impl Source {
    pub(crate) fn name(self) -> &'static str {
        match self {
            Self::Registration => "registration",
            Self::Start => "start",
            Self::Transcript => "transcript",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Found {
    pub(crate) session: String,
    pub(crate) source: Source,
    /// The conversation is in Claude Desktop's Code tab (桌面版): the caller connected through
    /// Claude Manager's plugin, its process is Claude Desktop's, or the transcript names the
    /// plugin's tool.
    pub(crate) is_desktop: bool,
}

/// What a connection's conversation was found to be, and when.
type Sighting = (Instant, Option<Found>);

/// The conversation a connection was last found in, and when.
#[derive(Debug, Clone, Default)]
pub(crate) struct ConversationSeen(Arc<Mutex<Option<Sighting>>>);

impl ConversationSeen {
    fn recent(&self) -> Option<Option<Found>> {
        let seen = self.0.lock().unwrap_or_else(PoisonError::into_inner);
        seen.as_ref()
            .filter(|(at, _)| at.elapsed() < SEEN_FOR)
            .map(|(_, found)| found.clone())
    }

    fn keep(&self, found: Option<Found>) {
        *self.0.lock().unwrap_or_else(PoisonError::into_inner) = Some((Instant::now(), found));
    }
}

/// When each main account's transcripts were last searched, and for which tasks.
#[derive(Default)]
pub(in crate::team) struct Backfills(Mutex<HashMap<InstanceId, (Instant, Vec<String>)>>);

impl Team {
    /// The conversation the caller's Claude Code is in, if its Linux can say; `fresh` asks again
    /// rather than reuse what this connection was found in moments ago.
    pub(in crate::team) async fn caller_conversation(
        &self,
        caller: &Caller,
        fresh: bool,
    ) -> Option<Found> {
        let process = caller.process.as_ref()?;
        if !fresh && let Some(recent) = caller.seen.recent() {
            return recent;
        }
        let open = tokio::time::timeout(
            REGISTRATION_LIMIT,
            self.linux.open_conversations(caller.leader),
        )
        .await
        .unwrap_or_default();
        let registered = open
            .into_iter()
            .find(|open| open.pid == process.pid)
            .map(|open| Found {
                session: open.session.to_ascii_lowercase(),
                source: Source::Registration,
                is_desktop: caller.is_desktop || open.desktop,
            });
        let found = registered.or_else(|| {
            process.session.clone().map(|session| Found {
                session,
                source: Source::Start,
                is_desktop: caller.is_desktop,
            })
        });
        caller.seen.keep(found.clone());
        found
    }

    /// A team call on a task that has no conversation yet makes the caller's conversation its
    /// own: tasks handed out before the daemon could tell, or while it could not ask.
    pub(in crate::team) async fn adopt_for_caller(&self, job: &str, caller: &Caller) {
        let is_orphan = self.board().get(job).is_some_and(|entry| {
            super::super::board::is_led_by(&entry.job, caller.leader)
                && entry.job.conversation.is_none()
        });
        if !is_orphan {
            return;
        }
        if let Some(found) = self.caller_conversation(caller, false).await {
            self.set_conversation(job, &found).await;
        }
    }

    /// Names a task's conversation unless it has one; true when it was set.
    pub(in crate::team) async fn set_conversation(&self, job: &str, found: &Found) -> bool {
        let is_new = self
            .board()
            .get(job)
            .is_some_and(|entry| entry.job.conversation.is_none());
        if !is_new {
            return false;
        }
        let (session, is_desktop) = (found.session.clone(), found.is_desktop);
        let changed = self
            .change(job, true, |entry| {
                entry.job.conversation.get_or_insert(session);
                entry.job.from_desktop = is_desktop;
            })
            .await;
        if changed.is_none() {
            return false;
        }
        tracing::info!(
            job,
            conversation = %found.session,
            source = found.source.name(),
            is_desktop,
            "a task's conversation is known"
        );
        self.publish_notifications().await;
        true
    }

    /// Looks for the conversations of `leader`'s tasks that have none in its transcripts, while
    /// its Linux runs; at most every half hour for the same tasks.
    pub(in crate::team) async fn backfill(&self, leader: InstanceId) {
        if self.linux.state(leader) != InstanceState::Running {
            return;
        }
        let since = jiff::Timestamp::now() - jiff::SignedDuration::from_hours(24 * BACKFILL_DAYS);
        let mut orphans: Vec<TeamJob> = self
            .board()
            .entries()
            .filter(|entry| {
                // A team's task reports to its goal, never to an account's own conversation.
                super::super::board::is_led_by(&entry.job, leader)
                    && entry.job.conversation.is_none()
                    && entry.job.created_at >= since
            })
            .map(|entry| entry.job.clone())
            .collect();
        if orphans.is_empty() {
            return;
        }
        orphans.sort_by_key(|job| std::cmp::Reverse(job.created_at));
        orphans.truncate(BACKFILL_JOBS);
        let mut jobs: Vec<String> = orphans.iter().map(|job| job.id.clone()).collect();
        jobs.sort();
        {
            let mut tried = self
                .backfills
                .0
                .lock()
                .unwrap_or_else(PoisonError::into_inner);
            if let Some((at, asked)) = tried.get(&leader)
                && at.elapsed() < BACKFILL_AGAIN
                && *asked == jobs
            {
                return;
            }
            tried.insert(leader, (Instant::now(), jobs.clone()));
        }
        let oldest = orphans
            .iter()
            .map(|job| job.created_at)
            .min()
            .unwrap_or(since);
        let found = match self
            .linux
            .find_delegations(leader, jobs.clone(), oldest.as_millisecond())
            .await
        {
            Ok(found) => found,
            Err(error) => {
                tracing::info!(%leader, %error, "could not look for tasks' conversations in transcripts");
                return;
            }
        };
        let mut named = 0_usize;
        for delegation in found {
            if !jobs.contains(&delegation.job) {
                continue;
            }
            if delegation.is_ambiguous {
                tracing::info!(job = %delegation.job, "more than one conversation holds a task's delegate call; the oldest is taken");
            }
            let found = Found {
                session: delegation.session,
                source: Source::Transcript,
                is_desktop: delegation.is_desktop,
            };
            named += usize::from(self.set_conversation(&delegation.job, &found).await);
        }
        tracing::info!(%leader, asked = jobs.len(), named, "looked for tasks' conversations in transcripts");
    }
}
