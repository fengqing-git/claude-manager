//! What the hook and `cm` write about a seat's sessions: each line becomes reports, and readings
//! of the usage, under the seat its session counts for (`monitoring/owners.rs`).

use std::collections::BTreeSet;
use std::sync::Arc;

use cm_instance::{HookEvent, MonitorLine};
use cm_model::InstanceId;
use jiff::{SignedDuration, Timestamp};
use tokio::time::Instant;

use super::Monitor;
use crate::claude_models::OwnRuns;
use crate::daemon::Daemon;
use crate::monitoring::event::{Reading, Report, WireEvent, WireUsage};
use crate::monitoring::owners::{self, Owner};

/// Lines older than Linux's current start (by this much) are left over from an earlier one.
const BOOT_SLACK_MS: i64 = 10_000;
/// A line's own time is used unless it is in the future or older than this.
const OLDEST_LINE: SignedDuration = SignedDuration::from_hours(24);

/// The daemon asked Claude Code what it offers: a session that began and ended without anyone in
/// it. Whatever else such a session said would count like any other's.
pub(super) fn is_own_run(runs: &OwnRuns, line: &MonitorLine) -> bool {
    matches!(
        line,
        MonitorLine::Hook(line)
            if matches!(line.event, HookEvent::SessionStart | HookEvent::SessionEnd)
    ) && runs.has(line.session())
}

impl Monitor {
    /// A line of the hook or of `cm`: a session's state, a refusal, or a usage reading.
    pub(super) fn hook_line(&mut self, id: InstanceId, line: &MonitorLine) {
        if is_own_run(&self.daemon.claude_models.own_runs, line) {
            return;
        }
        let Some(live) = self.accounts.get_mut(&id) else {
            return;
        };
        if !self.saved.is_reported(id) {
            return;
        }
        let seat = self.saved.accounts.get(&id).map(|seat| seat.email.as_str());
        if let Some(since) = live.running_since
            && line.at_ms() < since.as_millisecond() - BOOT_SLACK_MS
        {
            return;
        }
        let session = line.session();
        let before = match live.owners.of(session) {
            // Without a seat of its own, a session nothing was heard of yet is nobody's.
            Owner::Seat if seat.is_none() => &Owner::Nobody,
            before => before,
        };
        let owner = owners::owner(line.account(), seat, before, self.mailboxes.as_ref());
        if owner != *before {
            let ended = live.tracker.hand_over(session);
            let is_anyones = owner != Owner::Nobody;
            if let Some(ended) = ended {
                self.report(id, ended);
            }
            if let Some(live) = self.accounts.get_mut(&id) {
                live.owners.set(session, owner);
            }
            if !is_anyones {
                return;
            }
        } else if owner == Owner::Nobody {
            return;
        }
        self.owned_line(id, line);
    }

    fn owned_line(&mut self, id: InstanceId, line: &MonitorLine) {
        let Some(live) = self.accounts.get_mut(&id) else {
            return;
        };
        let now = Timestamp::now();
        let at = Timestamp::from_millisecond(line.at_ms())
            .ok()
            .filter(|at| *at <= now && *at >= now - OLDEST_LINE)
            .unwrap_or(now);
        let (reports, reading) = match line {
            MonitorLine::Hook(line) => (live.tracker.line(line, at, Instant::now()), None),
            MonitorLine::Refusal(line) => (live.tracker.refusal(line, at, Instant::now()), None),
            MonitorLine::Usage(usage) => {
                if *live.owners.of(&usage.session) == Owner::Seat {
                    share_usage(&self.daemon, id, usage);
                }
                (
                    live.tracker
                        .usage(&usage.session, Instant::now())
                        .into_iter()
                        .collect(),
                    Some(Reading::from_line(usage, at)),
                )
            }
        };
        for report in reports {
            self.report(id, report);
        }
        if let Some(reading) = reading
            && let Some(email) = self.reported_as(id, Some(line.session()))
        {
            let usage = WireUsage::new(reading, &email, id, &self.device);
            self.saved.push_usage(usage);
            self.is_dirty = true;
        }
    }

    pub(super) fn report(&mut self, id: InstanceId, report: Report) {
        let Some(email) = self.reported_as(id, report.session.as_deref()) else {
            return;
        };
        let event = WireEvent::new(report, &email, id, &self.device);
        self.saved.push(event);
        self.is_dirty = true;
    }

    /// The seat something is reported under: the account's own, if it is one's, or the one
    /// `session` counts for while that is listed.
    fn reported_as(&self, id: InstanceId, session: Option<&str>) -> Option<String> {
        let owner = session
            .zip(self.accounts.get(&id))
            .map_or(&Owner::Seat, |(session, live)| live.owners.of(session));
        match owner {
            Owner::Seat => Some(self.saved.accounts.get(&id)?.email.clone()),
            Owner::Listed(email) => self.mailboxes.as_ref()?.find(email),
            Owner::Nobody => None,
        }
    }

    /// The seats in use now: each monitored account's own, and any other listed one while a Claude
    /// Desktop session is open with it.
    pub(super) fn present(&self) -> Vec<String> {
        let mut emails: BTreeSet<String> = self.saved.present().into_iter().collect();
        for (id, live) in &self.accounts {
            if !self.saved.is_reported(*id) {
                continue;
            }
            emails.extend(
                live.owners
                    .listed()
                    .filter(|(session, _)| live.tracker.is_open(session))
                    .filter_map(|(_, email)| self.mailboxes.as_ref()?.find(email)),
            );
        }
        emails.into_iter().collect()
    }
}

/// What `cm` read of the seat's usage counts for the account's own readings too, as a chat
/// tab's report would: the phones' overview and the scheduler read them.
fn share_usage(daemon: &Arc<Daemon>, id: InstanceId, usage: &cm_instance::UsageLine) {
    let daemon = Arc::clone(daemon);
    let limits: Vec<(String, f64, Option<String>)> = usage
        .limits
        .iter()
        .map(|limit| {
            (
                limit.kind.clone(),
                limit.percent_used,
                limit.resets_at.clone(),
            )
        })
        .collect();
    tokio::spawn(async move {
        let limits: Vec<crate::team::SessionLimit<'_>> = limits
            .iter()
            .map(
                |(kind, percent_used, resets_at)| crate::team::SessionLimit {
                    kind,
                    percent_used: *percent_used,
                    resets_at: resets_at.as_deref(),
                },
            )
            .collect();
        daemon.team.observe_session_usage(id, &limits).await;
    });
}
