//! The system's own check of the person before developer mode goes on: Touch ID or the login
//! password on a Mac, Windows Hello on Windows, as for phone remote control. A computer with
//! nothing to verify with can't turn it on: no confirmation in the app alone stands in.
//! Development builds with the simulated runtime may take it as given (`CM_FAKE_PRESENCE`).

use async_trait::async_trait;
use cm_proto::ApiError;

use crate::remote::Remote;

#[async_trait]
pub(crate) trait Verifier: Send + Sync {
    async fn verify(&self) -> Result<(), ApiError>;
}

pub(crate) struct SystemVerifier(pub(crate) Remote);

#[async_trait]
impl Verifier for SystemVerifier {
    async fn verify(&self) -> Result<(), ApiError> {
        self.0.confirm_developer_mode().await
    }
}

/// Whether `CM_FAKE_PRESENCE=confirm` asks the development profile to take the system's
/// verification as given. The installed app ignores the variable.
#[cfg(feature = "fake")]
pub(crate) fn given(profile: cm_model::Profile) -> bool {
    profile == cm_model::Profile::Dev
        && cm_platform::env_override(cm_platform::EnvOverride::FakePresence)
            .is_some_and(|value| value == "confirm")
}

/// Verification taken as given: tests of developer mode with nobody at the computer.
#[cfg(feature = "fake")]
pub(crate) struct GivenVerifier;

#[cfg(feature = "fake")]
#[async_trait]
impl Verifier for GivenVerifier {
    async fn verify(&self) -> Result<(), ApiError> {
        tracing::warn!(
            "developer mode goes on without the system's verification (CM_FAKE_PRESENCE)"
        );
        Ok(())
    }
}
