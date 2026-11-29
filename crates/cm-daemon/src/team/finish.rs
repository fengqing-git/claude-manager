//! The end of a run: the state it reached (a report waits for review; a run paused for an
//! urgent task goes back to the head of its queue), its notification, its history entry, and
//! whether its worker rests.

use std::sync::{Arc, PoisonError};
use std::time::Duration;

use cm_proto::{TeamCheck, TeamHistoryEntry, TeamJobState};
use jiff::Timestamp;

use super::Team;
use super::board::{self, Entry};
use super::note::Note;
use super::orders::attempts::{self, RunEnd};
use super::recovery::{self, Recovery};
use super::report;
use super::runner::{Ended, RanUntil};
use super::scheduler::plan::WorkerKey;
use super::watchdog;

impl Team {
    /// Ends a run: the state it reached, its report and what the branch holds. A worker's
    /// report waits for the main account's review; a run paused for an urgent task goes back
    /// to the head of its queue. Every run is kept in the task's history, followed by
    /// `check`, the project's check that ran after it, whose word tells the run's end instead
    /// (`finish_checked`). The run ended at `ran_until`. A team's report may go elsewhere
    /// before 監工 hears of it (`review::Route`).
    pub(super) async fn finish_at(
        self: &Arc<Self>,
        id: &str,
        ended: Ended,
        check: Option<TeamCheck>,
        ran_until: RanUntil,
    ) {
        let checks: Vec<TeamCheck> = check.into_iter().collect();
        let routes = checks.is_empty();
        self.finish_with(id, ended, checks, ran_until, routes).await;
    }

    /// [`Team::finish_at`] with every check that ran after the run; the state the task
    /// reached. With `routes`, a report that would wake 監工 goes where `route_report` says
    /// first; otherwise the caller told, or held, its end.
    pub(super) async fn finish_with(
        self: &Arc<Self>,
        id: &str,
        ended: Ended,
        checks: Vec<TeamCheck>,
        ran_until: RanUntil,
        routes: bool,
    ) -> TeamJobState {
        let Ended {
            state,
            note,
            report,
            outcome,
            pending,
        } = ended;
        let state = if state == TeamJobState::Done {
            TeamJobState::Review
        } else {
            state
        };
        // A worker that asked waits for the answer instead.
        let state = self.settle_question(id, state);
        let now = ran_until.at;
        let (
            leader,
            priority,
            yielded,
            worker,
            is_quick,
            retries,
            check_ins,
            worker_name,
            was_paused,
            handing,
            role,
            failed,
        ) = {
            let board = self.board();
            let Some(entry) = board.get(id) else {
                return state;
            };
            // Named by its title: task numbers are never shown to the person.
            let yielded = entry
                .yielding_to
                .as_deref()
                .filter(|_| state == TeamJobState::Paused)
                .map(|urgent| {
                    board
                        .get(urgent)
                        .map_or_else(|| urgent.to_owned(), |urgent| urgent.job.title.clone())
                });
            let is_quick = entry.job.run_started_at.is_some_and(|started| {
                now.duration_since(started).unsigned_abs() < super::scheduler::QUICK_FAILURE
            });
            // Asked to pause by the person or the main account, rather than for an urgent task
            // or to go to another member.
            let was_paused = entry.job.state == TeamJobState::Pausing
                && entry.yielding_to.is_none()
                && entry.handing_over.is_none();
            (
                entry.job.leader,
                entry.job.priority,
                yielded,
                worker_key(entry),
                is_quick,
                entry.retries,
                entry.check_ins,
                entry.job.helper_name.clone(),
                was_paused,
                // A report wins over going to someone else: the work is done.
                entry.handing_over.filter(|_| state != TeamJobState::Review),
                entry
                    .role()
                    .map(|(team, role)| (team.to_owned(), role.to_owned())),
                entry.failed_members.clone(),
            )
        };
        let team_of_task = role.as_ref().map(|(team, _)| team.clone());
        // A task of a team goes by its role's rules.
        let role = match &role {
            Some((team, role)) => self.role_view(team, role).await,
            None => None,
        };
        // Counted from the history, which a restart keeps; the board's count when it cannot be
        // read. A team's task counts its tries on its member now.
        let (retries, check_ins) = match self.history_entries(id).await {
            Ok(entries) if role.is_some() => super::roles::switch::member_tries(&entries),
            Ok(entries) => recovery::automatic_tries(&entries),
            Err(_) => (retries, check_ins),
        };
        self.recheck_sign_in(worker.as_ref(), note.as_ref());
        let is_quick = is_quick || note.as_ref().is_some_and(recovery::is_failed_start);
        let state = if yielded.is_some() {
            TeamJobState::Queued
        } else {
            state
        };
        // Stopped for going quiet: whichever run goes on next starts with a check-in.
        let stall = match &note {
            Some(Note::Unresponsive { minutes, step, .. }) => Some((*minutes, step.clone())),
            _ => None,
        };
        // What the run itself came to, for its history and the worker's rest.
        let (ran, ran_note, ran_kind) = (
            state,
            note.as_ref().map(|note| note.text(cm_model::Language::En)),
            note.as_ref().map(Note::kind),
        );
        // A task someone paused stays paused, whatever ended its run meanwhile.
        let recovery = if yielded.is_some() || was_paused || handing.is_some() {
            Recovery::Keep
        } else {
            recovery::plan(&recovery::Facts {
                state,
                note: note.as_ref(),
                is_quick,
                retries,
                check_ins,
                max_retries: role
                    .as_ref()
                    .map_or(recovery::MAX_RETRIES, super::roles::switch::tries_on_member),
            })
        };
        let limit_until = match (&recovery, &worker) {
            (Recovery::Limited { reset, .. }, Some(WorkerKey::Agent(_))) => {
                Some(super::cause::agent_limit_until(
                    reset.as_deref(),
                    now,
                    &jiff::tz::TimeZone::system(),
                ))
            }
            (Recovery::Limited { reset, .. }, _) => Some(super::cause::limit_until(
                reset.as_deref(),
                now,
                &jiff::tz::TimeZone::system(),
            )),
            _ => None,
        };
        // An account's limit goes in its usage readings, with the window that decides whether
        // its tasks wait for it or go to someone else; an agent rests.
        let limit = match (&recovery, &worker, limit_until) {
            (Recovery::Limited { window, .. }, Some(WorkerKey::Account(account)), Some(until)) => {
                let (window, until) = self.limit_reached(*account, *window, until).await;
                Some((Some(window), until))
            }
            (_, _, Some(until)) => Some((None, until)),
            _ => None,
        };
        let is_reset_said = matches!(&recovery, Recovery::Limited { reset: Some(_), .. });
        // A task of a team may go to the next member of its role instead.
        let switch = handing.or_else(|| {
            let (role, worker) = (role.as_ref()?, worker.as_ref()?);
            super::roles::switch::switch_after_run(&super::roles::switch::RunFacts {
                state,
                note: note.as_ref(),
                recovery: &recovery,
                worker,
                role,
                failed: &failed,
                agent_reset: match &recovery {
                    Recovery::Limited { reset: Some(_), .. } => limit_until,
                    _ => None,
                },
                now,
            })
        });
        let recovery = if switch.is_some() {
            Recovery::Keep
        } else {
            recovery
        };
        let is_restart = matches!(recovery, Recovery::Restart(_));
        let is_try = matches!(recovery, Recovery::Retry(_) | Recovery::Requeue(_));
        // Back in the queue, or failing for good, with a note that says so.
        let (state, note, retries, check_ins) = match recovery {
            Recovery::Keep if state == TeamJobState::Review => (state, note, 0, 0),
            Recovery::Keep => (state, note, retries, check_ins),
            Recovery::Retry(next) | Recovery::Requeue(next) => (
                TeamJobState::Queued,
                Some(next),
                retries + 1,
                check_ins + u32::from(stall.is_some()),
            ),
            Recovery::Limited { .. } => (
                TeamJobState::Queued,
                limit.map(|(window, until)| Note::LimitWait {
                    worker: worker_name.clone(),
                    until,
                    window,
                }),
                retries,
                check_ins,
            ),
            Recovery::GiveUp(last) => (TeamJobState::Failed, Some(last), 0, 0),
            Recovery::Restart(next) => (TeamJobState::Queued, Some(next), retries, check_ins),
        };
        let (state, note, retries, check_ins) = match switch {
            Some(cause) => (
                TeamJobState::Queued,
                Some(Note::HandingOver {
                    from: worker_name.clone(),
                    cause,
                }),
                0,
                0,
            ),
            None => (state, note, retries, check_ins),
        };
        let pending = match stall {
            Some((minutes, step))
                if matches!(state, TeamJobState::Queued | TeamJobState::Paused) =>
            {
                Some(watchdog::with_check_in(pending, minutes, step.as_deref()))
            }
            _ => pending,
        };
        let is_requeued = state == TeamJobState::Queued && yielded.is_none();
        if is_requeued {
            tracing::info!(
                job = id,
                ran = board::state_name(ran),
                retries,
                "a task goes back to the queue by itself"
            );
        }
        let attempt = self.board().get(id).map(|entry| {
            attempts::attempt(
                entry,
                RunEnd {
                    state: ran,
                    note: ran_note.clone(),
                    note_kind: ran_kind,
                    report: report.as_deref(),
                    outcome: outcome.as_ref(),
                    now,
                    worked: entry.running_since.map_or(Duration::ZERO, |since| {
                        ran_until.instant.saturating_duration_since(since)
                    }),
                },
            )
        });
        // A review task's end is told on the task it reviews (`review`), never to 監工.
        let is_review_task = self.board().get(id).is_some_and(|entry| {
            entry
                .job
                .place
                .as_ref()
                .is_some_and(|place| place.flow.reviews.is_some())
        });
        let mut route = super::review::Route::Tell;
        let told = match state {
            TeamJobState::Done | TeamJobState::Review => report
                .as_deref()
                .map(super::report::summary)
                .or_else(|| note.as_ref().map(|note| note.text(cm_model::Language::En)))
                .unwrap_or_default(),
            _ => String::new(),
        };
        match (&yielded, is_requeued, note.as_ref()) {
            (Some(_), _, _) => {}
            // Whoever tells it instead does (the check after a report).
            (None, false, _) if !checks.is_empty() => {}
            (None, _, _) if is_review_task => {
                if state == TeamJobState::Review {
                    route = super::review::Route::Verdict;
                }
            }
            (None, false, note) if routes && state == TeamJobState::Review => {
                let changed = outcome.as_ref().and_then(|outcome| outcome.changed_files);
                route = self.route_report(id, true, changed).await;
                if route == super::review::Route::Tell {
                    self.notify_end(id, state, note, report.as_deref()).await;
                }
            }
            // A try at the start that will be made again is not news yet, nor a start over
            // without the conversation.
            (
                None,
                true,
                Some(
                    Note::Retrying { .. }
                    | Note::ConversationMissing { .. }
                    | Note::HandingOver { .. },
                ),
            ) => {}
            // It goes on by itself, but its conversation should know why it waits.
            (None, true, note) => {
                self.notify_end(id, TeamJobState::Paused, note, None).await;
            }
            (None, false, note) => {
                self.notify_end(id, state, note, report.as_deref()).await;
            }
        }
        // The run's history and its worker's rest are in place before its new state shows:
        // whatever acts on that state (a scheduling pass, `wait`, the app reading the history
        // again) would otherwise find the run missing, or start the next try without the rest.
        if let Some(attempt) = attempt {
            let (started, ended) = (attempt.started_at, attempt.ended_at);
            self.add_history(id, TeamHistoryEntry::Attempt(Box::new(attempt)))
                .await;
            // Counted in its team's hours today from now on, as its history is.
            self.run_ended(id, started, ended);
        }
        for check in checks {
            self.add_history(id, TeamHistoryEntry::Check(check)).await;
        }
        if is_try {
            // Tried again by itself: shown before the next run starts.
            self.add_history(
                id,
                TeamHistoryEntry::Retry(cm_proto::TeamRetry {
                    by: None,
                    at: Timestamp::now(),
                }),
            )
            .await;
        }
        // An agent already resting for its usage limit (another of its runs reached it first)
        // reached the same limit: counted once.
        let was_limited = {
            let rests = self.rests.lock().unwrap_or_else(PoisonError::into_inner);
            worker.as_ref().is_some_and(|worker| {
                rests
                    .resting(now)
                    .get(worker)
                    .is_some_and(|rest| rest.reason == cm_proto::TeamRestReason::Quota)
            })
        };
        let has_rests_changed = {
            let mut rests = self.rests.lock().unwrap_or_else(PoisonError::into_inner);
            match (ran, worker.clone()) {
                // An account's limit is in its usage readings already.
                (_, Some(WorkerKey::Account(_))) if limit.is_some() => false,
                (_, Some(worker)) if limit.is_some() => {
                    if let Some((_, until)) = limit {
                        rests.rest(worker, until, cm_proto::TeamRestReason::Quota);
                    }
                    true
                }
                // Not finding the conversation is not the worker failing to start.
                (TeamJobState::Failed, Some(worker)) if is_quick && !is_restart => {
                    rests.failed(worker, Timestamp::now());
                    true
                }
                (TeamJobState::Review, Some(worker)) => {
                    let was_resting = rests.resting(Timestamp::now()).contains_key(&worker);
                    rests.worked(&worker);
                    was_resting
                }
                _ => false,
            }
        };
        if has_rests_changed {
            self.publish_rests().await;
        }
        // An agent's limit lowers its usage estimate for a week (`dispatch::quota`).
        if let (Some(WorkerKey::Agent(agent)), Some((window, until))) = (&worker, limit)
            && !was_limited
        {
            self.record_agent_limit(agent, now, is_reset_said.then_some(until), window)
                .await;
        }
        let head = (yielded.is_some() || is_requeued).then(|| self.head_rank(id, priority));
        self.change(id, true, |entry| {
            entry.worked = entry.elapsed_until(ran_until.instant);
            entry.running_since = None;
            entry.wish = None;
            entry.yielding_to = None;
            // The next run says why it starts; going on unless something else is said.
            entry.run_cause = (cm_proto::TeamAttemptCause::Continue, None);
            entry.run_by = None;
            entry.run_tokens = None;
            entry.job.cancelling = false;
            entry.job.run_ended_at = Some(now);
            entry.pending = pending;
            entry.job.state = state;
            entry.retries = retries;
            entry.check_ins = check_ins;
            entry.is_retrying = is_try;
            entry.handing_over = None;
            // A paused member is left by the pause itself, while it lasts: once let go, it may
            // take the task again like anyone else.
            let avoids = switch.filter(|cause| *cause != cm_proto::TeamHandoverCause::MemberHeld);
            if let (Some(cause), Some(worker)) = (avoids, worker.clone()) {
                if cause == cm_proto::TeamHandoverCause::Failures {
                    entry.failed_members.insert(worker.clone());
                }
                entry.avoid = Some(worker);
                entry.avoid_cause = Some(cause);
            }
            // A report: whoever failed on it before may take it again.
            if state == TeamJobState::Review {
                entry.failed_members.clear();
            }
            // Its conversation could not be resumed: it starts over where its work is, with a
            // brief of what was done.
            if is_restart && entry.session.take().is_some() {
                let (from, cause) = entry
                    .handed_from
                    .clone()
                    .map_or((None, None), |(from, cause)| (Some(from), cause));
                let brief = super::handover::brief(
                    from.as_deref(),
                    cause,
                    &entry.base,
                    entry.job.summary.as_deref(),
                );
                entry.pending = Some(match entry.pending.take() {
                    Some(pending) => format!("{brief}\n\n{pending}"),
                    None => brief,
                });
            }
            // A new start goes from where the first one did, in its own worktree.
            if is_requeued && !entry.can_continue() && !entry.base.is_empty() {
                entry.order.base_ref = Some(entry.base.clone());
            }
            entry.note = match &yielded {
                Some(to) => Some(Note::Yielded { to: to.clone() }),
                None => note,
            };
            if let Some(rank) = head {
                entry.job.rank = rank;
            }
            if let Some(text) = &report {
                entry.job.summary = Some(report::summary(text));
            }
            if let Some(outcome) = outcome {
                entry.job.changed_files = outcome.changed_files;
                entry.outcome = Some(outcome);
            }
            if matches!(
                state,
                TeamJobState::Review | TeamJobState::Done | TeamJobState::Cancelled
            ) {
                entry.job.step = None;
            }
        })
        .await;
        // A team's task keeps its pack up to date with the branch and the report.
        self.handoff_after_run(id, report.as_deref()).await;
        self.note_run_end(id, state).await;
        tracing::info!(
            job = id,
            state = board::state_name(state),
            "a task run ended"
        );
        if let Some(team) = &team_of_task {
            // Its member may be free to lend now (`dispatch::reroute`).
            self.board().reroute_due(team);
            if board::is_finished(state) {
                self.settle_task(team, id).await;
            }
        }
        if board::is_finished(state) {
            match &team_of_task {
                Some(team) => self.prune_team(team).await,
                None => self.prune(leader).await,
            }
        }
        if route != super::review::Route::Tell {
            self.after_report(id, state, route, report.as_deref(), &told)
                .await;
        }
        self.kick();
        state
    }
}

/// Who worked on a task, if anyone yet.
pub(super) fn worker_key(entry: &Entry) -> Option<WorkerKey> {
    match (&entry.job.helper, &entry.job.agent) {
        (Some(helper), _) => Some(WorkerKey::Account(*helper)),
        (None, Some(agent)) => Some(WorkerKey::Agent(agent.clone())),
        (None, None) => None,
    }
}
