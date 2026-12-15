//! The person's way out when the background service holds its folder but does not answer:
//! stop it (asked first; from outside only when cm-client verifies it as this app's own), start
//! this app's, and wait for the supervisor to connect to it.

use std::path::Path;
use std::sync::atomic::Ordering;
use std::time::Duration;

use cm_client::{Paths, Replace};
use cm_proto::{ApiError, ErrorCode};

use super::{ConnectionState, DaemonLink};

/// The supervisor tries again at most 3 seconds after a failure.
const RECONNECT_WAIT: Duration = Duration::from_secs(15);

impl DaemonLink {
    /// The `cm-daemon` this app starts, if it starts one.
    pub(crate) fn daemon_program(&self) -> Option<&Path> {
        self.shared.link_options.daemon_program.as_deref()
    }

    /// Restarts the background service, stopping its accounts, and returns once the link is
    /// back (or has had time to be).
    pub(crate) async fn restart_daemon(&self) -> Result<(), ApiError> {
        if self.shared.is_remote {
            return Err(super::remote_refusal("restarting the background service"));
        }
        // Only a development build attached to the installed app's service never replaces it.
        if self.shared.link_options.replace == Replace::Never {
            return Err(ApiError::invalid_request(
                "a development build leaves the installed app's background service alone",
            ));
        }
        if self.shared.restarting.swap(true, Ordering::SeqCst) {
            return Err(ApiError::new(
                ErrorCode::Busy,
                "the background service is already restarting",
            ));
        }
        let _restarting = Restarting(self);
        let outcome = self.restart_once().await;
        if let Err(error) = &outcome {
            // The message may name the program's path; the code says enough.
            tracing::warn!(code = %error.code, "could not restart the background service");
        }
        outcome
    }

    async fn restart_once(&self) -> Result<(), ApiError> {
        let paths = Paths::from_env().map_err(|error| ApiError::internal(error.to_string()))?;
        tracing::info!("restarting the background service at the person's request");
        let welcome = cm_client::restart_daemon(&self.shared.link_options, &paths).await?;
        tracing::info!(pid = welcome.pid, "the background service started again");
        self.resume();
        let mut state = self.watch_state();
        let connected = state.wait_for(|state| *state == ConnectionState::Connected);
        if tokio::time::timeout(RECONNECT_WAIT, connected)
            .await
            .is_err()
        {
            tracing::warn!("the background service runs, but the app has not reconnected yet");
        }
        Ok(())
    }
}

/// Lets the next restart begin when this one ends, even when it is dropped half-way.
struct Restarting<'a>(&'a DaemonLink);

impl Drop for Restarting<'_> {
    fn drop(&mut self) {
        self.0.shared.restarting.store(false, Ordering::SeqCst);
    }
}
