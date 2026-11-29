//! Reaching sshd inside the guest through the management channel.

use std::time::{Duration, Instant};

use cm_guest::{GuestAuth, GuestClient, GuestError};
use cm_vm::GuestChannel;

use crate::error::{InstanceError, Result, chain};
use crate::state::{Failure, FailureKind};

const SSH_PORT: u32 = 22;
const HANDSHAKE_TIMEOUT: Duration = Duration::from_secs(10);
const FAST_PHASE: Duration = Duration::from_secs(10);
const FAST_RETRY: Duration = Duration::from_millis(250);
const SLOW_RETRY: Duration = Duration::from_secs(1);

/// Retries until SSH answers (every 250 ms for 10 s, then every second).
///
/// Until cloud-init's first run has installed the user and the host key, a
/// refusal or a foreign host key only means "not yet". Afterwards a foreign
/// host key means something else answers in the VM's place, which is fatal.
pub(crate) async fn wait_for_ssh(
    guest: &dyn GuestChannel,
    auth: &GuestAuth,
    is_first_boot: bool,
) -> Result<GuestClient, Failure> {
    let started = Instant::now();
    let mut attempts: u32 = 0;
    loop {
        attempts += 1;
        match connect_once(guest, auth).await {
            Ok(client) => {
                tracing::debug!(attempts, "SSH connected");
                return Ok(client);
            }
            Err(InstanceError::Guest(GuestError::HostKeyMismatch)) if !is_first_boot => {
                return Err(Failure::new(
                    FailureKind::HostKeyMismatch,
                    "Linux presented a host key that does not belong to this account",
                ));
            }
            Err(error) => tracing::debug!(attempts, error = %chain(&error), "SSH not ready yet"),
        }
        let pause = if started.elapsed() < FAST_PHASE {
            FAST_RETRY
        } else {
            SLOW_RETRY
        };
        tokio::time::sleep(pause).await;
    }
}

/// One management stream and SSH handshake.
pub(crate) async fn connect_once(
    guest: &dyn GuestChannel,
    auth: &GuestAuth,
) -> Result<GuestClient> {
    let stream = guest.connect(SSH_PORT).await?;
    tokio::time::timeout(HANDSHAKE_TIMEOUT, GuestClient::connect(stream, auth))
        .await
        .map_err(|_| InstanceError::Timeout {
            operation: "the SSH handshake",
            timeout: HANDSHAKE_TIMEOUT,
        })?
        .map_err(InstanceError::from)
}
