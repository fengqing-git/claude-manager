//! 全部暫停 (`docs/crew.md`〈暫停〉): nothing starts, and what works stops once its tool is done.

use std::sync::Arc;
use std::time::Duration;

use cm_proto::{ApiError, CrewTaskState, CrewWaitReason, Event, TeamsPauseState};
use jiff::Timestamp;
use tokio::sync::mpsc::error::TrySendError;
use tokio::time::Instant;

use super::Crew;
use super::actions::By;
use super::board::record::json;
use super::board::state::Event as Move;
use super::engine::Input;

/// How long a turn may go on until its tool is done.
const AT_LATEST: Duration = Duration::from_secs(10 * 60);

impl Crew {
    pub(crate) fn pause_state(&self) -> TeamsPauseState {
        let state = self.state();
        let is_paused = state.paused.is_some();
        let count = |held: bool| {
            let count = state
                .tasks
                .values()
                .filter(|task| match task.state {
                    CrewTaskState::Working => held && is_paused,
                    CrewTaskState::Waiting => {
                        let is_held = task
                            .live
                            .wait
                            .as_ref()
                            .is_some_and(|wait| wait.reason == CrewWaitReason::Paused);
                        is_held && (task.started_at.is_some() == held)
                    }
                    _ => false,
                })
                .count();
            u32::try_from(count).unwrap_or(u32::MAX)
        };
        TeamsPauseState {
            paused: is_paused,
            since: state.paused,
            plugin: state.paused_by.clone().filter(|_| is_paused),
            held: count(true),
            waiting: count(false),
        }
    }

    pub(crate) async fn pause_all(self: &Arc<Self>) -> Result<TeamsPauseState, ApiError> {
        self.pause_all_by(&By::You).await
    }

    /// [`Self::pause_all`] as `by` asked: which plugin paused it stays with the pause, and
    /// 駕駛員 hears it was that plugin.
    pub(super) async fn pause_all_by(
        self: &Arc<Self>,
        by: &By,
    ) -> Result<TeamsPauseState, ApiError> {
        if self.state().paused.is_none() {
            let now = Timestamp::now();
            let plugin = by.plugin().cloned();
            let kept = plugin.as_ref().map(json);
            self.store
                .call(move |store| store.set_crew_pause_by(Some(now), kept.as_deref()))
                .await?;
            {
                let mut state = self.state();
                state.paused = Some(now);
                state.paused_by = plugin.clone();
            }
            tracing::info!(
                plugin = plugin.as_ref().map(|plugin| plugin.id.as_str()),
                "all work of the crew is paused"
            );
            self.pause_runs().await;
            self.tell_paused(true, plugin.as_ref().map(crate::plugins::said::who))
                .await;
        }
        self.pause_changed().await;
        Ok(self.pause_state())
    }

    async fn pause_runs(self: &Arc<Self>) {
        let deadline = Instant::now() + AT_LATEST;
        let (running, between) = {
            let state = self.state();
            let mut running = Vec::new();
            let mut between = Vec::new();
            for task in state
                .tasks
                .values()
                .filter(|task| task.state == CrewTaskState::Working)
            {
                match task.usable_run() {
                    Some(run) => running.push((task.id.clone(), run.input.clone())),
                    None if task.live.run.is_none() => between.push(task.id.clone()),
                    None => {}
                }
            }
            (running, between)
        };
        for (id, input) in running {
            if let Err(TrySendError::Full(_)) = input.try_send(Input::PauseSoon { deadline }) {
                // It reads nothing just now, so it could not hear this either: it ends instead,
                // and goes on in its conversation later.
                tracing::warn!(task = id, "a run with a full inbox is ended for the pause");
                let _ = self.apply(&id, Move::Wait).await;
                self.tell_to_end(&id);
            }
        }
        // Between tries of a failed run nothing is under way.
        for id in between {
            let _ = self.apply(&id, Move::Wait).await;
        }
    }

    pub(crate) async fn resume_all(self: &Arc<Self>) -> Result<TeamsPauseState, ApiError> {
        self.resume_all_by(&By::You).await
    }

    /// [`Self::resume_all`] as `by` asked: a plugin resumes only what that plugin paused, never
    /// what the person or another plugin did.
    pub(super) async fn resume_all_by(
        self: &Arc<Self>,
        by: &By,
    ) -> Result<TeamsPauseState, ApiError> {
        let (is_paused, paused_by) = {
            let state = self.state();
            (state.paused.is_some(), state.paused_by.clone())
        };
        if is_paused {
            if let Some(plugin) = by.plugin() {
                let is_its_own = paused_by.as_ref().is_some_and(|by| by.id == plugin.id);
                if !is_its_own {
                    return Err(ApiError::invalid_request(
                        "only who paused all work resumes it: the person, or the plugin that did",
                    )
                    .with_param("reason", "not_its_pause"));
                }
            }
            self.store.call(|store| store.set_crew_pause(None)).await?;
            {
                let mut state = self.state();
                state.paused = None;
                state.paused_by = None;
            }
            tracing::info!("all work of the crew goes on");
            self.tell_paused(false, by.plugin().map(crate::plugins::said::who))
                .await;
        }
        self.pause_changed().await;
        Ok(self.pause_state())
    }

    async fn pause_changed(self: &Arc<Self>) {
        self.pass().await;
        self.events
            .publish(Event::CrewPauseState(self.pause_state()));
        if let Some(lead) = self.lead() {
            lead.recheck();
        }
    }
}
