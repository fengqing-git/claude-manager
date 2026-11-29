use std::future::Future;
use std::io;
use std::panic::AssertUnwindSafe;
use std::time::Duration;

use futures::FutureExt;
use serde::Serialize;
use serde_json::Value;

use super::Result;

#[async_trait::async_trait(?Send)]
pub(super) trait Scenario {
    type Participant;

    async fn launch(&mut self, index: usize) -> Result<Self::Participant>;
    async fn exercise(&mut self, participants: &mut [Self::Participant]) -> Result<Value>;
    async fn revoke(&mut self, index: usize) -> Result<()>;
    async fn close(participant: &mut Self::Participant) -> Result<()>;
    fn observe(&self) -> Value;
}

#[derive(Clone, Default, Serialize)]
pub(super) struct Step {
    pub(super) attempted: bool,
    pub(super) passed: bool,
    pub(super) failure: Option<String>,
}

impl Step {
    pub(super) fn from_result<T>(result: &Result<T>) -> Self {
        Self {
            attempted: true,
            passed: result.is_ok(),
            failure: result.as_ref().err().map(ToString::to_string),
        }
    }
}

#[derive(Serialize)]
pub(super) struct Report {
    pub(super) passed: bool,
    pub(super) exercise: Option<Value>,
    pub(super) failure: Option<String>,
    pub(super) launches: [Step; 2],
    pub(super) revocations: [Step; 3],
    pub(super) closes: [Step; 2],
    pub(super) before_cleanup: Value,
    pub(super) after_cleanup: Value,
}

impl Report {
    pub(super) fn result(&self) -> Result<()> {
        if self.passed {
            return Ok(());
        }
        let mut failures = self
            .failure
            .iter()
            .chain(
                self.launches
                    .iter()
                    .chain(&self.revocations)
                    .chain(&self.closes)
                    .filter_map(|step| step.failure.as_ref()),
            )
            .cloned()
            .collect::<Vec<_>>();
        failures.dedup();
        Err(io::Error::other(if failures.is_empty() {
            "fixture cleanup was not fully verified".to_owned()
        } else {
            failures.join("; ")
        })
        .into())
    }
}

pub(super) async fn protected<T>(
    phase: &str,
    limit: Option<Duration>,
    future: impl Future<Output = Result<T>>,
) -> Result<T> {
    let attempt = AssertUnwindSafe(async {
        match limit {
            Some(limit) => tokio::time::timeout(limit, future)
                .await
                .map_err(|error| io::Error::other(format!("{phase}: {error}")))?,
            None => future.await,
        }
    })
    .catch_unwind()
    .await;
    match attempt {
        Ok(result) => result,
        Err(_) => Err(io::Error::other(format!("{phase}: fixture panicked")).into()),
    }
}

pub(super) async fn run<S: Scenario>(scenario: &mut S) -> Report {
    let mut participants = Vec::with_capacity(2);
    let mut launches = std::array::from_fn(|_| Step::default());
    let outcome = protected("host exercise", None, async {
        for (index, step) in launches.iter_mut().enumerate() {
            let launched = protected("participant launch", None, scenario.launch(index)).await;
            *step = Step::from_result(&launched);
            participants.push(launched?);
        }
        scenario.exercise(&mut participants).await
    })
    .await;
    let before_cleanup = scenario.observe();
    let mut revocations = std::array::from_fn(|_| Step::default());
    for (index, step) in revocations.iter_mut().enumerate() {
        let revoked = protected(
            "fixture permission removal",
            Some(Duration::from_secs(30)),
            scenario.revoke(index),
        )
        .await;
        *step = Step::from_result(&revoked);
    }
    let mut closes = std::array::from_fn(|_| Step::default());
    let closing =
        futures::future::join_all(participants.iter_mut().map(|participant| async move {
            Step::from_result(
                &protected(
                    "fixture participant close",
                    Some(Duration::from_secs(90)),
                    S::close(participant),
                )
                .await,
            )
        }))
        .await;
    for (step, closed) in closes.iter_mut().zip(closing) {
        *step = closed;
    }
    let after_cleanup = scenario.observe();
    Report {
        passed: outcome.is_ok()
            && launches.iter().all(|step| step.passed)
            && revocations.iter().all(|step| step.passed)
            && closes.iter().all(|step| step.passed),
        exercise: outcome.as_ref().ok().cloned(),
        failure: outcome.as_ref().err().map(ToString::to_string),
        launches,
        revocations,
        closes,
        before_cleanup,
        after_cleanup,
    }
}

#[path = "devtools_acceptance_local_cleanup_tests.rs"]
mod tests;
