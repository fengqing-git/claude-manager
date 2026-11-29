//! Cross review between engines (交叉審查, `docs/team-dispatch.md`〈交叉審查〉): a report that
//! passed its checks and is risky or large (as the team's policy says) is reviewed by a member
//! running another AI before 監工 hears of it. The review is a task of its own, pinned to the
//! reviewer; its verdict either tells 監工 the task passed, or sends the task back to its
//! member (`by: reviewer`), at most [`cm_proto::MAX_REVIEW_ROUNDS`] rounds.
//!
//! Where a report goes first is decided here too ([`Route`]): an integration task to part A2,
//! a review task's verdict to the task it reviews.

mod pick;
pub(in crate::team) mod text;
pub(in crate::team) mod verdict;

use std::sync::Arc;

use cm_proto::{
    CrossReview, MAX_REVIEW_ROUNDS, REVIEW_SMALL_LINES, TaskSize, TeamActivityWhat,
    TeamCrossReview, TeamCrossReviewOutcome, TeamHistoryEntry, TeamJobFlow, TeamJobState,
    TeamMemberName, TeamNotificationKind, TeamPriority, TeamReviewFinding, TeamReviewLink,
    TeamReviewTarget, TeamReviewVerdict, TeamRisk, TeamSpeaker, TeamWork, TeamWorker, WorkKind,
};
use jiff::Timestamp;

use self::verdict::Verdict;
use super::Team;
use super::board::Entry;
use super::finish::worker_key;
use super::roles::activity::Line;
use super::scheduler::plan::WorkerKey;
use super::scheduler::roles::Tally;
use super::spawn::SpawnAsk;

/// The integration tasks handed to part A2, for tests of its hook.
#[cfg(test)]
static INTEGRATIONS_REPORTED: std::sync::Mutex<Vec<String>> = std::sync::Mutex::new(Vec::new());

#[cfg(test)]
pub(in crate::team) fn integrations_reported() -> Vec<String> {
    INTEGRATIONS_REPORTED
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
        .clone()
}

/// Where a report that would wake 監工 goes first.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(in crate::team) enum Route {
    /// 監工 hears of it now, as before.
    Tell,
    /// An integration task whose checks passed: part A2 verifies and accepts it.
    Integration,
    /// A review task: its verdict goes to the task it reviews.
    Verdict,
    /// Another engine reviews it first.
    CrossReview,
}

/// Whether the team's policy reviews work of `risk` and `size` (`normal` risk counts as low).
pub(in crate::team) fn is_reviewed(policy: CrossReview, risk: TeamRisk, size: TaskSize) -> bool {
    match policy {
        CrossReview::Off => false,
        CrossReview::All => true,
        CrossReview::RiskyOrLarge => {
            matches!(risk, TeamRisk::Medium | TeamRisk::High) || size == TaskSize::Large
        }
    }
}

/// What the scheduler knows of a reported task, for cross review.
struct Reported {
    team: String,
    goal: Option<String>,
    folder: String,
    leader: cm_model::InstanceId,
    title: String,
    criteria: Option<String>,
    author: WorkerKey,
    base: String,
    head: Option<String>,
    priority: TeamPriority,
    lines: u32,
    link: Option<TeamReviewLink>,
}

impl Team {
    /// Where task `id`'s report goes before 監工 hears of it; `has_passed`: every check passed
    /// (or none ran), `changed`: the files its branch changes as the run's end read them.
    pub(in crate::team) async fn route_report(
        &self,
        id: &str,
        has_passed: bool,
        changed: Option<u32>,
    ) -> Route {
        let (team, risk, size, kind) = {
            let board = self.board();
            let Some(entry) = board.get(id) else {
                return Route::Tell;
            };
            let Some(place) = entry.job.place.as_ref() else {
                return Route::Tell;
            };
            if place.flow.reviews.is_some() {
                return Route::Verdict;
            }
            if place.flow.integrates.is_some() {
                return if has_passed {
                    Route::Integration
                } else {
                    Route::Tell
                };
            }
            let changed = changed.or(entry.job.changed_files).unwrap_or(0);
            if place.is_legacy || place.role.is_none() || changed == 0 {
                return Route::Tell;
            }
            let work = place.work.as_ref();
            (
                place.team.clone(),
                entry.job.risk,
                work.and_then(|work| work.size).unwrap_or_default(),
                work.and_then(|work| work.kind),
            )
        };
        if matches!(kind, Some(WorkKind::Review | WorkKind::Acceptance)) {
            return Route::Tell;
        }
        let Some(found) = self.role_team(&team).await else {
            return Route::Tell;
        };
        if is_reviewed(found.dispatch.cross_review, risk, size) {
            Route::CrossReview
        } else {
            Route::Tell
        }
    }

    /// Does what `route` says with task `id`'s report, once its run ended in `state`; `told`
    /// is what 監工 would have heard of it. A report that did not end in review is told as
    /// before.
    pub(in crate::team) async fn after_report(
        self: &Arc<Self>,
        id: &str,
        state: TeamJobState,
        route: Route,
        report: Option<&str>,
        told: &str,
    ) {
        if state != TeamJobState::Review {
            if route != Route::Verdict {
                self.notify(id, TeamNotificationKind::Finished, told).await;
            }
            return;
        }
        match route {
            Route::Tell => {}
            Route::Integration => {
                #[cfg(test)]
                INTEGRATIONS_REPORTED
                    .lock()
                    .unwrap_or_else(std::sync::PoisonError::into_inner)
                    .push(id.to_owned());
                if !self.integration_reported(id).await {
                    self.notify(id, TeamNotificationKind::Finished, told).await;
                }
            }
            Route::Verdict => self.review_reported(id, report).await,
            Route::CrossReview => {
                if !self.start_cross_review(id).await {
                    self.notify(id, TeamNotificationKind::Finished, told).await;
                }
            }
        }
    }

    /// Hands out the review of task `id`, which waits in review: the next round with the same
    /// reviewer while it may, else a new one. False when nobody could review it (the round is
    /// kept as skipped, and 監工 reviews it as before).
    pub(in crate::team) async fn start_cross_review(self: &Arc<Self>, id: &str) -> bool {
        let Some(reported) = self.reported(id) else {
            return false;
        };
        let round = match &reported.link {
            Some(link)
                if link.verdict == Some(TeamReviewVerdict::Changes)
                    && link.round < MAX_REVIEW_ROUNDS =>
            {
                link.round + 1
            }
            _ => 1,
        };
        let previous = reported
            .link
            .as_ref()
            .filter(|_| round > 1)
            .map(|link| link.reviewer.worker.clone());
        let size = if reported.lines <= REVIEW_SMALL_LINES {
            TaskSize::Small
        } else {
            TaskSize::Medium
        };
        let Some(team) = self.role_team(&reported.team).await else {
            return false;
        };
        let world = self.routing_reading(&reported.team).await.world;
        let reviewer = {
            let tally = Tally::of(&self.board());
            pick::Pick {
                team: &team,
                world: &world,
                tally: &tally,
                author: &reported.author,
                size,
            }
            .reviewer(previous.as_ref())
        };
        let Some(reviewer) = reviewer else {
            tracing::info!(job = id, round, "nobody could review a task");
            self.conclude(id, round, None, TeamCrossReviewOutcome::Skipped, None, None)
                .await;
            return false;
        };
        let Some(head) = reported.head.clone() else {
            return false;
        };
        let (since, findings) = self.last_round(id, round).await;
        let report = self.report(id).await;
        let task = text::task(&text::Ask {
            title: &reported.title,
            criteria: reported.criteria.as_deref(),
            base: &reported.base,
            head: &head,
            since: since.as_deref(),
            round,
            report: report.as_deref(),
            findings: &findings,
        });
        let ask = SpawnAsk {
            team: reported.team.clone(),
            goal: reported.goal.clone(),
            folder: reported.folder.clone(),
            leader: reported.leader,
            title: format!("Review \"{}\"", reported.title),
            task,
            criteria: Some(text::CRITERIA.to_owned()),
            work: TeamWork {
                kind: Some(WorkKind::Review),
                size: Some(size),
                ..TeamWork::default()
            },
            risk: TeamRisk::Low,
            priority: reported.priority,
            role: Some(reviewer.role.clone()),
            base: Some(head),
            continues: None,
            pin: Some(reviewer.member.worker.clone()),
            flow: TeamJobFlow {
                reviews: Some(TeamReviewTarget {
                    job: id.to_owned(),
                    round,
                }),
                ..TeamJobFlow::default()
            },
        };
        let job = match self.spawn_task(ask).await {
            Ok(job) => job,
            Err(problem) => {
                tracing::warn!(job = id, problem, "a review task could not be handed out");
                self.conclude(id, round, None, TeamCrossReviewOutcome::Skipped, None, None)
                    .await;
                return false;
            }
        };
        let link = TeamReviewLink {
            reviewer: reviewer.member.clone(),
            job: Some(job.id.clone()),
            round,
            verdict: None,
            same_engine: reviewer.same_engine,
            at: Timestamp::now(),
        };
        self.change(id, true, |entry| {
            if let Some(place) = entry.job.place.as_mut() {
                place.flow.review = Some(link);
            }
        })
        .await;
        self.keep_links(id).await;
        tracing::info!(
            job = id,
            review = job.id,
            round,
            "a task went to cross review"
        );
        true
    }

    /// What starting a review of task `id` reads from the board.
    fn reported(&self, id: &str) -> Option<Reported> {
        let board = self.board();
        let entry = board.get(id)?;
        let place = entry.job.place.as_ref()?;
        let lines = entry
            .outcome
            .as_ref()
            .map(|outcome| {
                outcome
                    .files
                    .iter()
                    .map(|file| {
                        file.added
                            .unwrap_or(0)
                            .saturating_add(file.removed.unwrap_or(0))
                    })
                    .fold(0_u32, u32::saturating_add)
            })
            .unwrap_or(0);
        Some(Reported {
            team: place.team.clone(),
            goal: place.goal.clone(),
            folder: entry.job.folder.clone(),
            leader: entry.job.leader,
            title: entry.job.title.clone(),
            criteria: entry.order.criteria.clone(),
            author: worker_key(entry)?,
            base: entry.base.clone(),
            head: head(entry),
            priority: entry.job.priority,
            lines,
            link: place.flow.review.clone(),
        })
    }

    /// The commit the last round reviewed and what it found, from the second round on.
    async fn last_round(&self, id: &str, round: u32) -> (Option<String>, Vec<TeamReviewFinding>) {
        if round <= 1 {
            return (None, Vec::new());
        }
        let entries = self.history_entries(id).await.unwrap_or_default();
        let last = entries.iter().rev().find_map(|entry| match entry {
            TeamHistoryEntry::CrossReview(review) if review.round + 1 == round => Some(review),
            _ => None,
        });
        let since = last
            .and_then(|review| review.job.as_deref())
            .and_then(|job| {
                self.board()
                    .get(job)
                    .and_then(|entry| entry.order.base_ref.clone())
            });
        (
            since,
            last.map(|review| review.findings.clone())
                .unwrap_or_default(),
        )
    }

    /// Review task `id` reported: its verdict goes to the task it reviews. Without one it is
    /// asked once more; then the task it reviews goes to 監工 as before.
    async fn review_reported(self: &Arc<Self>, id: &str, report: Option<&str>) {
        let Some((target, round)) = self.target_of(id) else {
            return;
        };
        let entries = self.history_entries(id).await.unwrap_or_default();
        let given = verdict::given(&entries, id).or_else(|| report.and_then(verdict::written));
        if !self.is_open_review(&target, id) {
            // The task it reviews was decided meanwhile: the review is done with, unread.
            self.close_review_task(id, "the reviewed task was decided meanwhile")
                .await;
            return;
        }
        let Some(given) = given else {
            let was_asked = entries.iter().any(|entry| {
                matches!(entry, TeamHistoryEntry::Review(review)
                    if review.by == TeamSpeaker::Check
                        && review.verdict == cm_proto::TeamVerdict::SentBack)
            });
            if !was_asked
                && self
                    .send_back(id, text::NO_VERDICT.to_owned(), TeamSpeaker::Check)
                    .await
                    .is_ok()
            {
                return;
            }
            self.close_review_task(id, "no verdict").await;
            self.no_verdict(&target, round, id).await;
            return;
        };
        self.close_review_task(id, "verdict given").await;
        self.judged(&target, round, id, given).await;
    }

    /// Review task `id` failed or was cancelled: the task it reviews goes to 監工 as before.
    pub(in crate::team) async fn review_ended(&self, id: &str) {
        let Some((target, round)) = self.target_of(id) else {
            return;
        };
        if self.is_open_review(&target, id) {
            self.no_verdict(&target, round, id).await;
        }
    }

    /// The task a review task reviews, and the round.
    fn target_of(&self, id: &str) -> Option<(String, u32)> {
        self.board()
            .get(id)
            .and_then(|entry| entry.job.place.as_ref()?.flow.reviews.clone())
            .map(|target| (target.job, target.round))
    }

    /// Whether `review` is the open review of `target`, which still waits in review.
    fn is_open_review(&self, target: &str, review: &str) -> bool {
        self.board().get(target).is_some_and(|entry| {
            entry.job.state == TeamJobState::Review
                && entry
                    .job
                    .place
                    .as_ref()
                    .and_then(|place| place.flow.review.as_ref())
                    .is_some_and(|link| link.job.as_deref() == Some(review))
        })
    }

    /// Claude Manager accepts a review task that is done with.
    async fn close_review_task(self: &Arc<Self>, id: &str, why: &str) {
        if let Err(refusal) = self
            .accept(
                id,
                Some(format!("Cross review: {why}.")),
                TeamSpeaker::Check,
            )
            .await
        {
            tracing::warn!(job = id, why = ?refusal.text(), "a review task could not be accepted");
        }
    }

    /// No verdict came: the round ends so, and 監工 reviews the task as before.
    async fn no_verdict(&self, target: &str, round: u32, review: &str) {
        let reviewer = self.reviewer_of(review);
        self.conclude(
            target,
            round,
            reviewer,
            TeamCrossReviewOutcome::NoVerdict,
            None,
            Some(review),
        )
        .await;
        let told = self.told_of(target, "Cross review gave no verdict.").await;
        self.notify(target, TeamNotificationKind::Finished, &told)
            .await;
    }

    /// A verdict came: 監工 hears the task passed, or the task goes back to its member, or after
    /// the last round 監工 decides.
    async fn judged(self: &Arc<Self>, target: &str, round: u32, review: &str, given: Verdict) {
        let reviewer = self.reviewer_of(review);
        let name = reviewer
            .as_ref()
            .map(|worker| worker.name.clone())
            .unwrap_or_default();
        let engine = self.reviewer_engine(target).await;
        let outcome = verdict::outcome(given.verdict);
        self.conclude(target, round, reviewer, outcome, Some(&given), Some(review))
            .await;
        match given.verdict {
            TeamReviewVerdict::Pass => {
                let head = text::head(
                    &name,
                    engine,
                    true,
                    given.summary.as_deref(),
                    &given.findings,
                );
                let told = self.told_of(target, &head).await;
                self.notify(target, TeamNotificationKind::Finished, &told)
                    .await;
            }
            TeamReviewVerdict::Changes if round < MAX_REVIEW_ROUNDS => {
                let feedback = text::changes(round, given.summary.as_deref(), &given.findings);
                if let Err(refusal) = self
                    .send_back(target, feedback, TeamSpeaker::Reviewer)
                    .await
                {
                    tracing::warn!(job = target, why = ?refusal.text(), "a cross review could not send a task back");
                    let told = self
                        .told_of(target, "Cross review asked for changes.")
                        .await;
                    self.notify(target, TeamNotificationKind::Finished, &told)
                        .await;
                }
            }
            TeamReviewVerdict::Changes => {
                // The last round: 監工 decides, and it counts as a rejection.
                if let Some(planned) = self.plan_rejection(target).await {
                    self.apply_rejection(target, planned, false).await;
                }
                if self
                    .board()
                    .get(target)
                    .is_some_and(|entry| entry.job.state == TeamJobState::Review)
                {
                    let head = text::head(
                        &name,
                        engine,
                        false,
                        given.summary.as_deref(),
                        &given.findings,
                    );
                    let told = self.told_of(target, &head).await;
                    self.notify(target, TeamNotificationKind::Finished, &told)
                        .await;
                }
            }
        }
    }

    /// Ends round `round` of `target`'s review: its link, its history and the feed.
    async fn conclude(
        &self,
        target: &str,
        round: u32,
        reviewer: Option<TeamWorker>,
        outcome: TeamCrossReviewOutcome,
        given: Option<&Verdict>,
        review: Option<&str>,
    ) {
        let now = Timestamp::now();
        let same_engine = self
            .board()
            .get(target)
            .and_then(|entry| {
                entry
                    .job
                    .place
                    .as_ref()?
                    .flow
                    .review
                    .as_ref()
                    .map(|link| link.same_engine)
            })
            .unwrap_or(false);
        self.change(target, true, |entry| {
            if let Some(link) = entry
                .job
                .place
                .as_mut()
                .and_then(|place| place.flow.review.as_mut())
            {
                link.job = None;
                link.verdict = given.map(|given| given.verdict);
                link.at = now;
            }
        })
        .await;
        self.keep_links(target).await;
        self.add_history(
            target,
            TeamHistoryEntry::CrossReview(TeamCrossReview {
                round,
                outcome,
                reviewer: reviewer.clone(),
                same_engine,
                summary: given.and_then(|given| given.summary.clone()),
                findings: given
                    .map(|given| given.findings.clone())
                    .unwrap_or_default(),
                job: review.map(str::to_owned),
                at: now,
            }),
        )
        .await;
        self.feed_review(target, round, outcome, reviewer).await;
    }

    /// The feed's line for a round of review; `worker` is the reviewer.
    async fn feed_review(
        &self,
        target: &str,
        round: u32,
        outcome: TeamCrossReviewOutcome,
        reviewer: Option<TeamWorker>,
    ) {
        let found = self.board().get(target).and_then(|entry| {
            let place = entry.job.place.as_ref()?;
            Some((place.team.clone(), place.role.clone(), place.goal.clone()))
        });
        let Some((team, role, goal)) = found else {
            return;
        };
        let worker = reviewer.and_then(|reviewer| {
            let worker = match (reviewer.helper, reviewer.agent) {
                (Some(account), _) => cm_proto::TeamMemberRef::Account(account),
                (None, Some(agent)) => cm_proto::TeamMemberRef::Agent(agent),
                (None, None) => return None,
            };
            Some(TeamMemberName {
                worker,
                name: reviewer.name,
            })
        });
        self.add_activity(
            &team,
            Line {
                role,
                job: Some(target.to_owned()),
                goal,
                worker,
                what: TeamActivityWhat::CrossReviewed { outcome, round },
            },
        )
        .await;
    }

    /// Who did review task `id`.
    fn reviewer_of(&self, id: &str) -> Option<TeamWorker> {
        self.board().get(id).and_then(|entry| {
            worker_key(entry)?;
            Some(TeamWorker {
                helper: entry.job.helper,
                agent: entry.job.agent.clone(),
                name: entry.job.helper_name.clone(),
            })
        })
    }

    /// The engine of `target`'s reviewer, as 監工 reads it.
    async fn reviewer_engine(&self, target: &str) -> Option<cm_proto::WorkerEngine> {
        let (team, reviewer) = {
            let board = self.board();
            let place = board.get(target)?.job.place.as_ref()?;
            (
                place.team.clone(),
                place.flow.review.as_ref()?.reviewer.worker.clone(),
            )
        };
        let world = self.routing_reading(&team).await.world;
        pick::engine_of(&world, &reviewer)
    }

    /// What 監工 hears of task `id` after a review: `head`, then the start of its report.
    async fn told_of(&self, id: &str, head: &str) -> String {
        let summary = self
            .report(id)
            .await
            .map(|report| super::report::summary(&report))
            .or_else(|| {
                self.board()
                    .get(id)
                    .and_then(|entry| entry.job.summary.clone())
            })
            .unwrap_or_default();
        if summary.is_empty() {
            head.to_owned()
        } else {
            format!("{head}\n\nIts report begins:\n{summary}")
        }
    }

    /// Task `id` was decided while its review was open (accepted, sent back by someone else,
    /// cancelled): the review task stops.
    pub(in crate::team) async fn drop_open_review(&self, id: &str) {
        let open = self
            .board()
            .get(id)
            .and_then(|entry| entry.job.place.as_ref()?.flow.review.as_ref()?.job.clone());
        let Some(review) = open else {
            return;
        };
        self.change(id, true, |entry| {
            if let Some(link) = entry
                .job
                .place
                .as_mut()
                .and_then(|place| place.flow.review.as_mut())
            {
                link.job = None;
            }
        })
        .await;
        self.keep_links(id).await;
        let is_open = self
            .board()
            .get(&review)
            .is_some_and(|entry| !super::board::is_finished(entry.job.state));
        // Boxed: cancelling settles the review task, which may come back here.
        if is_open && let Err(refusal) = Box::pin(self.cancel(&review, TeamSpeaker::Check)).await {
            tracing::warn!(job = review, why = ?refusal.text(), "an open review could not stop");
        }
    }
}

/// The author's commit when its last run ended.
fn head(entry: &Entry) -> Option<String> {
    entry
        .outcome
        .as_ref()
        .and_then(|outcome| outcome.commits.last())
        .and_then(|line| line.split_whitespace().next())
        .map(str::to_owned)
}

#[cfg(test)]
mod tests;

#[cfg(test)]
mod policy_tests {
    use super::*;

    #[test]
    fn the_policy_reviews_risky_or_large_work_or_all_or_none() {
        use CrossReview::{All, Off, RiskyOrLarge};
        use TaskSize::{Large, Medium, Small};
        use TeamRisk::{High, Low, Medium as Mid, Normal};
        for (policy, risk, size, is) in [
            (RiskyOrLarge, Mid, Small, true),
            (RiskyOrLarge, High, Small, true),
            (RiskyOrLarge, Low, Large, true),
            (RiskyOrLarge, Low, Medium, false),
            (RiskyOrLarge, Normal, Medium, false),
            (All, Normal, Small, true),
            (Off, High, Large, false),
        ] {
            assert_eq!(
                is_reviewed(policy, risk, size),
                is,
                "{policy:?} {risk:?} {size:?}"
            );
        }
    }
}
