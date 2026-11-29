//! The part of a remote method that waits on the chat service or the daemon: it runs in a
//! task of its own, and its answer goes back to the session, which wakes the subsystem to
//! send it. A conversation's commands go one after another in the order they came, as the
//! contract asks; everything else runs side by side, at most as many as the phone may have
//! in progress. Every task ends with the session.

use std::future::Future;
use std::pin::Pin;

use cm_remote::RequestId;
use cm_remote::api::ApiError;
use tokio::sync::mpsc;
use tokio::task::{AbortHandle, JoinSet};

use crate::remote::service::{Answer, Finished, Wake};

pub(crate) type JobFuture = Pin<Box<dyn Future<Output = Result<Answer, ApiError>> + Send>>;

/// Work a method left for later.
pub(crate) enum Job {
    /// Runs beside the others.
    Free(JobFuture),
    /// Runs after the commands before it.
    Ordered(JobFuture),
}

pub(crate) struct Work {
    tasks: JoinSet<()>,
    finished: mpsc::UnboundedSender<Finished>,
    results: mpsc::UnboundedReceiver<Finished>,
    lane: mpsc::UnboundedSender<(RequestId, JobFuture)>,
    wake: Wake,
}

impl Work {
    pub(crate) fn new(wake: Wake) -> Self {
        let (finished, results) = mpsc::unbounded_channel();
        let (lane, mut queued) = mpsc::unbounded_channel::<(RequestId, JobFuture)>();
        let mut tasks = JoinSet::new();
        {
            let finished = finished.clone();
            let wake = wake.clone();
            tasks.spawn(async move {
                while let Some((id, job)) = queued.recv().await {
                    let result = job.await;
                    if finished.send(Finished { id, result }).is_err() {
                        return;
                    }
                    wake.wake();
                }
            });
        }
        Self {
            tasks,
            finished,
            results,
            lane,
            wake,
        }
    }

    pub(crate) fn run(&mut self, id: RequestId, job: Job) {
        match job {
            Job::Ordered(future) => {
                if self.lane.send((id, future)).is_err() {
                    let _ = self.finished.send(Finished {
                        id,
                        result: Err(ApiError::Internal),
                    });
                }
            }
            Job::Free(future) => {
                let finished = self.finished.clone();
                let wake = self.wake.clone();
                self.tasks.spawn(async move {
                    let result = future.await;
                    if finished.send(Finished { id, result }).is_ok() {
                        wake.wake();
                    }
                });
            }
        }
    }

    /// Runs `task` until it ends or the session does.
    pub(crate) fn spawn(&mut self, task: impl Future<Output = ()> + Send + 'static) -> AbortHandle {
        self.tasks.spawn(task)
    }

    /// The answers ready now.
    pub(crate) fn take(&mut self) -> Vec<Finished> {
        while self.tasks.try_join_next().is_some() {}
        let mut finished = Vec::new();
        while let Ok(one) = self.results.try_recv() {
            finished.push(one);
        }
        finished
    }
}
