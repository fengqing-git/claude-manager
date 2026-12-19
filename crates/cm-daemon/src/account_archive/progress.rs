//! `account.archive.progress` for an operation its client named, and `account.archive.cancel`.

use std::sync::{Arc, Mutex, PoisonError};
use std::time::{Duration, Instant};

use cm_proto::{AccountArchiveProgress, ApiError, ArchiveOperation, ArchiveStage, Event};
use tokio_util::sync::CancellationToken;

use crate::events::EventBus;

/// At most four reports a second, besides one at every change of stage.
const EVERY: Duration = Duration::from_millis(250);

/// Reports how far an archive operation got. Clones report the same operation; one made
/// without an operation name reports nothing.
#[derive(Clone, Default)]
pub(super) struct Progress(Option<Arc<Shared>>);

struct Shared {
    events: EventBus,
    operation: ArchiveOperation,
    state: Mutex<State>,
}

struct State {
    stages: Vec<ArchiveStage>,
    stage: ArchiveStage,
    done: u64,
    total: u64,
    sent: Option<Instant>,
}

impl Progress {
    pub(super) fn new(
        events: &EventBus,
        operation: Option<ArchiveOperation>,
        stages: Vec<ArchiveStage>,
    ) -> Self {
        let Some(operation) = operation else {
            return Self(None);
        };
        let stage = stages.first().copied().unwrap_or(ArchiveStage::Preparing);
        let progress = Self(Some(Arc::new(Shared {
            events: events.clone(),
            operation,
            state: Mutex::new(State {
                stages,
                stage,
                done: 0,
                total: 0,
                sent: None,
            }),
        })));
        progress.update(|_| true);
        progress
    }

    /// Reports nothing, for work nobody follows, such as a check running alongside another.
    pub(super) fn silent() -> Self {
        Self(None)
    }

    /// The stages still to come replace those after the current one.
    pub(super) fn plan(&self, coming: &[ArchiveStage]) {
        self.update(|state| {
            let current = state
                .stages
                .iter()
                .position(|stage| *stage == state.stage)
                .map_or(0, |index| index + 1);
            state.stages.truncate(current);
            state.stages.extend(coming.iter().copied());
            true
        });
    }

    /// Starts `stage`, which handles `total` bytes (0 when unknown).
    pub(super) fn stage(&self, stage: ArchiveStage, total: u64) {
        self.update(|state| {
            if !state.stages.contains(&stage) {
                let at = state
                    .stages
                    .iter()
                    .position(|known| *known == state.stage)
                    .map_or(state.stages.len(), |index| index + 1);
                state.stages.insert(at, stage);
            }
            state.stage = stage;
            state.done = 0;
            state.total = total;
            true
        });
    }

    /// A stage that learns its size reports it at once.
    pub(super) fn total(&self, total: u64) {
        self.update(|state| {
            let changed = state.total != total;
            state.total = total;
            changed
        });
    }

    pub(super) fn advance(&self, bytes: u64) {
        self.update(|state| {
            state.done = state.done.saturating_add(bytes);
            false
        });
    }

    pub(super) fn set(&self, done: u64) {
        self.update(|state| {
            state.done = done;
            false
        });
    }

    /// Applies `change`, which says whether to report at once, then reports when one is due.
    fn update(&self, change: impl FnOnce(&mut State) -> bool) {
        let Some(shared) = &self.0 else {
            return;
        };
        let now = Instant::now();
        let event = {
            let mut state = shared.state.lock().unwrap_or_else(PoisonError::into_inner);
            let urgent = change(&mut state);
            let due = state
                .sent
                .is_none_or(|sent| now.duration_since(sent) >= EVERY);
            if !urgent && !due {
                return;
            }
            state.sent = Some(now);
            AccountArchiveProgress {
                operation: shared.operation.clone(),
                stage: state.stage,
                stages: state.stages.clone(),
                done: if state.total > 0 {
                    state.done.min(state.total)
                } else {
                    state.done
                },
                total: state.total,
            }
        };
        shared
            .events
            .publish(Event::AccountArchiveProgress(Box::new(event)));
    }
}

/// The operation now running, so a client can cancel it by name.
static RUNNING: Mutex<Option<(ArchiveOperation, CancellationToken)>> = Mutex::new(None);

/// Names the running operation until dropped.
pub(super) struct Registration(Option<ArchiveOperation>);

pub(super) fn register(
    operation: Option<&ArchiveOperation>,
    token: &CancellationToken,
) -> Registration {
    if let Some(operation) = operation {
        *RUNNING.lock().unwrap_or_else(PoisonError::into_inner) =
            Some((operation.clone(), token.clone()));
    }
    Registration(operation.cloned())
}

impl Drop for Registration {
    fn drop(&mut self) {
        let mut running = RUNNING.lock().unwrap_or_else(PoisonError::into_inner);
        if running
            .as_ref()
            .is_some_and(|(operation, _)| Some(operation) == self.0.as_ref())
        {
            *running = None;
        }
    }
}

/// Stops the named operation; one that already ended needs nothing.
pub(crate) fn cancel(operation: &ArchiveOperation) -> Result<(), ApiError> {
    let running = RUNNING.lock().unwrap_or_else(PoisonError::into_inner);
    if let Some((current, token)) = running.as_ref()
        && current == operation
    {
        tracing::info!("an account archive operation was cancelled by its client");
        token.cancel();
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn operation(name: &str) -> ArchiveOperation {
        ArchiveOperation::try_from(name.to_owned()).unwrap()
    }

    fn reports(
        events: &mut tokio::sync::broadcast::Receiver<Event>,
    ) -> Vec<AccountArchiveProgress> {
        let mut found = Vec::new();
        while let Ok(event) = events.try_recv() {
            if let Event::AccountArchiveProgress(progress) = event {
                found.push(*progress);
            }
        }
        found
    }

    #[test]
    fn reports_every_stage_change_but_throttles_bytes() {
        let bus = EventBus::new();
        let mut events = bus.subscribe();
        let progress = Progress::new(
            &bus,
            Some(operation("export-1")),
            vec![ArchiveStage::Preparing, ArchiveStage::Writing],
        );
        progress.stage(ArchiveStage::Writing, 1000);
        for _ in 0..100 {
            progress.advance(10);
        }
        progress.stage(ArchiveStage::Verifying, 0);
        let seen = reports(&mut events);
        assert_eq!(seen.len(), 3, "{seen:?}");
        assert_eq!(seen[0].stage, ArchiveStage::Preparing);
        assert_eq!(seen[1].stage, ArchiveStage::Writing);
        assert_eq!(seen[1].total, 1000);
        assert_eq!(seen[2].stage, ArchiveStage::Verifying);
        assert_eq!(
            seen[2].stages,
            vec![
                ArchiveStage::Preparing,
                ArchiveStage::Writing,
                ArchiveStage::Verifying
            ]
        );
        assert!(
            seen.iter()
                .all(|report| report.operation.as_str() == "export-1")
        );
    }

    #[test]
    fn a_new_plan_keeps_the_stages_already_reached() {
        let bus = EventBus::new();
        let mut events = bus.subscribe();
        let progress = Progress::new(
            &bus,
            Some(operation("export-2")),
            vec![ArchiveStage::Preparing, ArchiveStage::Scanning],
        );
        progress.plan(&[ArchiveStage::LinuxCopy, ArchiveStage::Writing]);
        let last = reports(&mut events).pop().unwrap();
        assert_eq!(
            last.stages,
            vec![
                ArchiveStage::Preparing,
                ArchiveStage::LinuxCopy,
                ArchiveStage::Writing
            ]
        );
    }

    #[test]
    fn an_unnamed_operation_reports_nothing() {
        let bus = EventBus::new();
        let mut events = bus.subscribe();
        let progress = Progress::new(&bus, None, vec![ArchiveStage::Preparing]);
        progress.stage(ArchiveStage::Writing, 5);
        assert!(reports(&mut events).is_empty());
    }

    #[test]
    fn only_the_named_operation_is_cancelled() {
        let token = CancellationToken::new();
        let registration = register(Some(&operation("import-7")), &token);
        cancel(&operation("import-8")).unwrap();
        assert!(!token.is_cancelled());
        cancel(&operation("import-7")).unwrap();
        assert!(token.is_cancelled());
        drop(registration);
        assert!(RUNNING.lock().unwrap().is_none());
    }
}
