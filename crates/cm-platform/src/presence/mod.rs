//! Asking the operating system whether the person at the computer is its owner, before a change
//! that lets something else control it. The system shows its own dialog and answers the program
//! that asked, so another program cannot answer in the person's place.
//!
//! - **macOS**: LocalAuthentication's `deviceOwnerAuthentication`: Touch ID or a paired Apple
//!   Watch, and the login password when neither is there. The dialog reads
//!   "“<app>” is trying to <reason>." and needs no window of the asking program.
//! - **Windows**: Windows Hello (face, fingerprint or PIN) through
//!   `IUserConsentVerifierInterop::RequestVerificationForWindowAsync`, owned by the foreground
//!   window, which is the app's own when the person just pressed its button. The reason is the
//!   whole message. A computer without Windows Hello set up has nothing to verify with.
//! - **Elsewhere**: nothing to verify with.

use std::io;

use thiserror::Error;

#[cfg(target_os = "macos")]
mod macos;
#[cfg(windows)]
mod windows;

/// Longest reason in bytes; the dialogs have room for a sentence.
pub const MAX_REASON_BYTES: usize = 512;

/// How the person answered.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Outcome {
    /// The owner of this login confirmed.
    Verified,
    /// The person closed the dialog, or the system did.
    Cancelled,
    /// What the person gave was not right, too often, or the method is locked.
    Failed,
    /// This computer has nothing to verify with: no login password on macOS; Windows Hello not
    /// set up, not present or turned off by policy, or no interface for desktop programs to it
    /// (Windows 10, by the documentation).
    Unavailable,
}

#[derive(Debug, Error)]
pub enum PresenceError {
    #[error("the reason must be 1 to {MAX_REASON_BYTES} bytes")]
    Reason,
    /// No dialog can be shown now, as in a login without a screen, or with no foreground window
    /// to own it on Windows.
    #[error("the system can't show its verification dialog now")]
    NotShown,
    /// Another verification holds the system's authenticator.
    #[error("the system's verification is busy")]
    Busy,
    #[error("the system's verification failed to run")]
    System(#[source] io::Error),
}

/// Asks the system to verify the owner, showing `reason`. Dropping the future before it ends
/// closes the dialog.
pub async fn confirm_owner(reason: &str) -> Result<Outcome, PresenceError> {
    if reason.trim().is_empty() || reason.len() > MAX_REASON_BYTES {
        return Err(PresenceError::Reason);
    }
    #[cfg(target_os = "macos")]
    {
        macos::confirm(reason).await
    }
    #[cfg(windows)]
    {
        windows::confirm(reason).await
    }
    #[cfg(not(any(target_os = "macos", windows)))]
    {
        Ok(Outcome::Unavailable)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn refuses_a_reason_the_dialog_could_not_show() {
        for reason in ["", "   ", &"a".repeat(MAX_REASON_BYTES + 1)] {
            assert!(matches!(
                confirm_owner(reason).await,
                Err(PresenceError::Reason)
            ));
        }
    }
}
