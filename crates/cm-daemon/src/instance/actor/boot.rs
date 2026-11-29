//! Starting an account: the boot runs in its own task and reports back to the actor.

use cm_proto::{ApiError, BootPhase, Event, InstanceState, InstanceStatus, Progress};
use tokio_util::sync::CancellationToken;

use super::Actor;
use crate::instance::command::{Command, Reply};
use crate::runtime::{Account, Machine, ProgressFn};

/// A boot in progress; `generation` tells its reports apart from those of a cancelled one.
pub(super) struct Boot {
    pub(super) generation: u64,
    pub(super) cancel: CancellationToken,
    pub(super) waiters: Vec<Reply<InstanceStatus>>,
}

impl Actor {
    pub(super) fn begin_boot(&mut self, account: Account) {
        let Some(commands) = self.myself.upgrade() else {
            return;
        };
        self.generation += 1;
        let generation = self.generation;
        let cancel = CancellationToken::new();
        self.set_state(InstanceState::Starting {
            phase: account.first_phase(),
        });
        let progress_commands = commands.clone();
        let progress: ProgressFn = Box::new(move |phase, percent| {
            let _ = progress_commands.send(Command::BootProgress {
                generation,
                phase,
                percent,
            });
        });
        let instance = self.instance.clone();
        let token = cancel.clone();
        tokio::spawn(async move {
            let result = account.boot(&instance, &progress, &token).await;
            if result.is_ok() {
                progress(BootPhase::Ready, None);
            }
            let _ = commands.send(Command::BootFinished { generation, result });
        });
        self.boot = Some(Boot {
            generation,
            cancel,
            waiters: Vec::new(),
        });
    }

    pub(super) fn boot_progress(&mut self, generation: u64, phase: BootPhase, percent: Option<u8>) {
        let is_current = self
            .boot
            .as_ref()
            .is_some_and(|boot| boot.generation == generation);
        if !is_current {
            return;
        }
        if self.state() != (InstanceState::Starting { phase }) {
            self.set_state(InstanceState::Starting { phase });
        }
        if percent.is_some() {
            self.context
                .events
                .publish(Event::InstanceProgress(Progress {
                    instance: self.instance.id,
                    phase,
                    percent,
                }));
        }
    }

    pub(super) fn boot_finished(&mut self, generation: u64, result: Result<Machine, ApiError>) {
        let Some(boot) = self.boot.take_if(|boot| boot.generation == generation) else {
            // A cancelled boot finished after all; make sure nothing keeps running.
            if let (Ok(machine), Some(account)) = (result, self.account.as_ref()) {
                account.discard(machine);
            }
            return;
        };
        let outcome = match result {
            Ok(machine) => {
                self.machine = Some(machine);
                // A proxy lost while the boot finished stays visible.
                let lost_proxy = self.lost_proxy.clone();
                self.status.send_modify(|status| {
                    status.last_error = lost_proxy;
                    status.pending_restart = false;
                });
                self.set_state(InstanceState::Running);
                self.adopt_runtime_now();
                // Linux may have gone away again before the boot's report arrived.
                match self.state() {
                    InstanceState::Failed { error } => Err(error),
                    _ => {
                        self.reschedule_idle();
                        Ok(self.snapshot())
                    }
                }
            }
            Err(error) => {
                tracing::warn!(instance = %self.instance.id, code = %error.code, "an account failed to start");
                self.status.send_modify(|status| {
                    status.last_error = Some(error.clone());
                    status.setup = None;
                    status.claude_code = None;
                    status.proxy_health = None;
                    status.receiver_plugins.clear();
                });
                self.set_state(InstanceState::Failed {
                    error: error.clone(),
                });
                Err(error)
            }
        };
        for waiter in boot.waiters {
            let _ = waiter.send(outcome.clone());
        }
    }
}
