//! Workers that take no new tasks for a while. One whose runs fail right after they start
//! rests 1, 2, 4 … 30 minutes, so that a signed-out account or a broken agent does not fail
//! the whole queue one task after another; one that reached its usage limit rests until the
//! limit resets ([`Rests::rest`]; an account's usage is the quota book's, `team/quota`). A
//! rest ends early with the first run that reports, or when a person ends it (`team.endRest`,
//! an agent's check that passes). A task the main account hands to the worker by name right
//! now (`delegate`) still starts after failed starts, and an agent's past its limit too: what
//! its last run said may be out of date, and a limit it is still at rests it again.

use std::collections::HashMap;
use std::time::Duration;

use cm_proto::TeamRestReason;
use jiff::Timestamp;

use super::plan::WorkerKey;

/// A failure within this long of the run's start counts.
pub(in crate::team) const QUICK_FAILURE: Duration = Duration::from_secs(90);
/// The first rest after failed starts; it doubles with each failure in a row, to 30.
const REST_UNIT: Duration = Duration::from_secs(60);
const LONGEST_REST_UNITS: u32 = 30;

/// Until when a worker rests, and why.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(in crate::team) struct Rest {
    pub(in crate::team) until: Timestamp,
    pub(in crate::team) reason: TeamRestReason,
    /// For an account out of (or close to the end of) its usage: the window.
    pub(in crate::team) window: Option<cm_proto::TeamQuotaWindow>,
}

pub(in crate::team) struct Rests {
    /// With the failures in a row that led to it.
    workers: HashMap<WorkerKey, (Rest, u32)>,
    /// What one minute of rest after failed starts lasts (tests shrink it).
    unit: Duration,
}

impl Default for Rests {
    fn default() -> Self {
        Self {
            workers: HashMap::new(),
            unit: REST_UNIT,
        }
    }
}

impl Rests {
    /// A run of `worker` failed right after it started.
    pub(in crate::team) fn failed(&mut self, worker: WorkerKey, now: Timestamp) {
        let failures = self
            .workers
            .get(&worker)
            .map_or(0, |(_, failures)| *failures)
            .saturating_add(1);
        let rest = self
            .unit
            .saturating_mul(1 << failures.saturating_sub(1).min(5))
            .min(self.unit.saturating_mul(LONGEST_REST_UNITS));
        let until = now.checked_add(rest).unwrap_or(now);
        // A failed start while out of quota does not cut the quota's rest short.
        if let Some((kept, _)) = self.workers.get(&worker)
            && kept.reason == TeamRestReason::Quota
            && kept.until > until
        {
            let kept = *kept;
            self.workers.insert(worker, (kept, failures));
            return;
        }
        self.workers.insert(
            worker,
            (
                Rest {
                    until,
                    reason: TeamRestReason::StartFailures,
                    window: None,
                },
                failures,
            ),
        );
    }

    /// `worker` rests until `until` (its usage limit resets then, say). A later rest it already
    /// has stays.
    pub(in crate::team) fn rest(
        &mut self,
        worker: WorkerKey,
        until: Timestamp,
        reason: TeamRestReason,
    ) {
        let failures = self
            .workers
            .get(&worker)
            .map_or(0, |(_, failures)| *failures);
        let is_later = self
            .workers
            .get(&worker)
            .is_none_or(|(rest, _)| rest.until < until);
        if is_later {
            self.workers.insert(
                worker,
                (
                    Rest {
                        until,
                        reason,
                        window: None,
                    },
                    failures,
                ),
            );
        }
    }

    pub(in crate::team) fn set_unit(&mut self, unit: Duration) {
        self.unit = unit;
    }

    /// The first rest that ends after `now`: a pass is due then.
    pub(in crate::team) fn next_end(&self, now: Timestamp) -> Option<Timestamp> {
        self.workers
            .values()
            .map(|(rest, _)| rest.until)
            .filter(|until| *until > now)
            .min()
    }

    pub(in crate::team) fn worked(&mut self, worker: &WorkerKey) {
        self.workers.remove(worker);
    }

    /// Ends `worker`'s rest now, as a person asks, its failed starts forgotten; whether it
    /// was resting.
    pub(in crate::team) fn end(&mut self, worker: &WorkerKey, now: Timestamp) -> bool {
        self.workers
            .remove(worker)
            .is_some_and(|(rest, _)| rest.until > now)
    }

    /// Forgets `worker`'s failed starts, as when what made them is fixed; a rest for its quota
    /// stays. Whether there was a rest to end.
    pub(in crate::team) fn forgive_failures(&mut self, worker: &WorkerKey) -> bool {
        let is_failures = self
            .workers
            .get(worker)
            .is_some_and(|(rest, _)| rest.reason == TeamRestReason::StartFailures);
        if is_failures {
            self.workers.remove(worker);
        }
        is_failures
    }

    /// Who rests at `now`, and until when.
    pub(in crate::team) fn resting(&self, now: Timestamp) -> HashMap<WorkerKey, Rest> {
        self.workers
            .iter()
            .filter(|(_, (rest, _))| rest.until > now)
            .map(|(worker, (rest, _))| (worker.clone(), *rest))
            .collect()
    }
}

#[cfg(test)]
mod tests {
    use cm_model::InstanceId;

    use super::*;

    #[test]
    fn rests_double_up_to_half_an_hour_and_end_with_a_run_that_works() {
        let mut rests = Rests::default();
        let worker = WorkerKey::Account(InstanceId::generate());
        let start = Timestamp::from_second(1_000_000).unwrap();
        let after = |duration: Duration| start.checked_add(duration).unwrap();
        rests.failed(worker.clone(), start);
        let rest = rests.resting(start)[&worker];
        assert_eq!(rest.reason, TeamRestReason::StartFailures);
        assert_eq!(rest.until, after(REST_UNIT));
        assert!(!rests.resting(after(REST_UNIT)).contains_key(&worker));
        rests.failed(worker.clone(), start);
        assert!(
            rests.resting(after(REST_UNIT)).contains_key(&worker),
            "two minutes now"
        );
        for _ in 0..10 {
            rests.failed(worker.clone(), start);
        }
        assert!(
            rests
                .resting(after(
                    REST_UNIT * LONGEST_REST_UNITS - Duration::from_secs(1)
                ))
                .contains_key(&worker)
        );
        assert!(
            !rests
                .resting(after(REST_UNIT * LONGEST_REST_UNITS))
                .contains_key(&worker),
            "never longer"
        );
        rests.worked(&worker);
        assert!(rests.resting(start).is_empty());
    }

    #[test]
    fn forgiving_failed_starts_keeps_a_quota_rest() {
        let mut rests = Rests::default();
        let (failing, limited) = (
            WorkerKey::Account(InstanceId::generate()),
            WorkerKey::Agent("a0001".into()),
        );
        let now = Timestamp::from_second(1_000_000).unwrap();
        rests.failed(failing.clone(), now);
        rests.rest(
            limited.clone(),
            now.checked_add(Duration::from_secs(3600)).unwrap(),
            TeamRestReason::Quota,
        );
        assert!(rests.forgive_failures(&failing));
        assert!(!rests.forgive_failures(&failing), "nothing left to forgive");
        assert!(!rests.forgive_failures(&limited));
        assert_eq!(rests.resting(now).keys().collect::<Vec<_>>(), [&limited]);
    }

    #[test]
    fn a_person_ends_a_rest_of_either_reason_and_its_failures_start_afresh() {
        let mut rests = Rests::default();
        let (limited, failing) = (
            WorkerKey::Agent("a0001".into()),
            WorkerKey::Account(InstanceId::generate()),
        );
        let now = Timestamp::from_second(1_000_000).unwrap();
        rests.rest(
            limited.clone(),
            now.checked_add(Duration::from_secs(5 * 24 * 3600)).unwrap(),
            TeamRestReason::Quota,
        );
        for _ in 0..4 {
            rests.failed(failing.clone(), now);
        }
        assert!(rests.end(&limited, now));
        assert!(rests.end(&failing, now));
        assert!(rests.resting(now).is_empty());
        assert!(!rests.end(&limited, now), "nothing left to end");
        rests.failed(failing.clone(), now);
        assert_eq!(
            rests.resting(now)[&failing].until,
            now.checked_add(REST_UNIT).unwrap(),
            "the next failed start rests the first minute again"
        );
        rests.rest(limited.clone(), now, TeamRestReason::Quota);
        assert!(
            !rests.end(&limited, now),
            "a rest that is over is not ended"
        );
    }

    #[test]
    fn a_usage_limit_rests_until_it_resets() {
        let mut rests = Rests::default();
        let worker = WorkerKey::Agent("a0001".into());
        let now = Timestamp::from_second(1_000_000).unwrap();
        let reset = now.checked_add(Duration::from_secs(3 * 3600)).unwrap();
        rests.rest(worker.clone(), reset, TeamRestReason::Quota);
        rests.failed(worker.clone(), now);
        assert_eq!(
            rests.resting(now)[&worker].until,
            reset,
            "a failed start does not cut the quota's rest short"
        );
        rests.rest(worker.clone(), now, TeamRestReason::Quota);
        assert_eq!(
            rests.resting(now)[&worker],
            Rest {
                until: reset,
                reason: TeamRestReason::Quota,
                window: None,
            },
            "the later rest stays"
        );
    }
}
