//! While the account's Linux disk is on its way to another place (`crate::disk_move`): nothing
//! starts the account but the move itself, once, to see that the disk works from there.

use std::sync::Arc;

use cm_proto::{ApiError, ErrorCode, InstanceState};
use tokio_util::sync::CancellationToken;

use super::{Actor, deleting, restoring};
use crate::instance::command::{Moving, Reply};
use crate::runtime::{Account, Machine};

impl Actor {
    /// Keeps a stopped account from starting, being deleted or moving a second time.
    pub(super) fn begin_move(&mut self, moving: Moving) -> Result<(), ApiError> {
        match self.state() {
            InstanceState::Stopped | InstanceState::Failed { .. } => {}
            InstanceState::Moving { .. } => return Err(self.is_moving()),
            InstanceState::Deleting => return Err(deleting()),
            InstanceState::Starting { .. } | InstanceState::Running | InstanceState::Stopping => {
                return Err(ApiError::new(
                    ErrorCode::Busy,
                    "stop the account before moving its Linux disk",
                ));
            }
        }
        // A restore or an export works on the accounts while it holds the gate.
        let context = Arc::clone(&self.context);
        let Ok(_unpaused) = context.lifecycle.try_read() else {
            return Err(restoring());
        };
        self.set_state(moving.into());
        Ok(())
    }

    /// Shows how far the move is.
    pub(super) fn move_on(&mut self, moving: Moving) {
        let next = InstanceState::from(moving);
        if matches!(self.state(), InstanceState::Moving { .. }) && self.state() != next {
            self.set_state(next);
        }
    }

    /// The account may start again; with `error`, it shows as having failed to.
    pub(super) fn finish_move(&mut self, error: Option<ApiError>) {
        if !matches!(self.state(), InstanceState::Moving { .. }) {
            return;
        }
        match error {
            None => self.set_state(InstanceState::Stopped),
            Some(error) => {
                self.status
                    .send_modify(|status| status.last_error = Some(error.clone()));
                self.set_state(InstanceState::Failed { error });
            }
        }
    }

    /// Starts Linux and stops it again, while the account goes on showing that it moves.
    /// `reply` hears whether Linux came up, once it is down.
    pub(super) fn try_disk(&mut self, reply: Reply<()>) {
        match self.permit_trial() {
            Ok(account) => self.begin_boot(account, Some(reply)),
            Err(refused) => {
                let _ = reply.send(Err(refused));
            }
        }
    }

    fn permit_trial(&self) -> Result<Account, ApiError> {
        if self.boot.is_some() || !matches!(self.state(), InstanceState::Moving { .. }) {
            return Err(ApiError::internal("the account's disk is not being moved"));
        }
        let account = self
            .account
            .clone()
            .ok_or_else(|| self.context.unavailable())?;
        self.context.auth.permit(&self.instance)?;
        // Whoever holds the gate found the account moving, and leaves it alone.
        if self.context.lifecycle.try_read().is_err() {
            return Err(restoring());
        }
        Ok(account)
    }

    pub(super) async fn trial_finished(
        &mut self,
        trial: Reply<()>,
        result: Result<Machine, ApiError>,
    ) {
        let outcome = match result {
            Ok(machine) => {
                self.machine = Some(machine);
                self.stop_linux(&CancellationToken::new()).await;
                // Whatever kept it from starting before is over; a lost proxy stays visible.
                let lost_proxy = self.lost_proxy.clone();
                self.status
                    .send_modify(|status| status.last_error = lost_proxy);
                Ok(())
            }
            Err(error) => {
                tracing::warn!(instance = %self.instance.id, code = %error.code, "an account did not start from its moved disk");
                Err(error)
            }
        };
        let _ = trial.send(outcome);
    }

    /// The daemon ends: a start that only tries the disk must not outlive it.
    pub(super) async fn abandon_trial(&mut self, force: &CancellationToken) {
        if let Some(boot) = self.boot.take_if(|boot| boot.trial.is_some()) {
            boot.cancel.cancel();
            self.stop_linux(force).await;
        }
    }

    pub(super) fn is_moving(&self) -> ApiError {
        crate::disk_move::in_progress(self.instance.name.as_str())
    }
}
