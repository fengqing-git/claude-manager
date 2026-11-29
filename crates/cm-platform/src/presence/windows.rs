//! Windows Hello through `UserConsentVerifier`. A desktop program gives the window that owns the
//! dialog (`IUserConsentVerifierInterop`); the daemon has none, so it gives the foreground one,
//! which is the app's when the person just pressed its button there. The app lets the daemon
//! take the foreground for this (`AllowSetForegroundWindow`), so the dialog comes up in front.
//! The interface is documented from Windows 11 (build 22000) on.
#![allow(unsafe_code)]

use std::io;

use windows::Security::Credentials::UI::{
    UserConsentVerificationResult, UserConsentVerifier, UserConsentVerifierAvailability,
};
use windows::Win32::Foundation::{E_NOINTERFACE, HWND};
use windows::Win32::System::WinRT::IUserConsentVerifierInterop;
use windows::core::{HSTRING, Interface};
use windows_sys::Win32::UI::WindowsAndMessaging::GetForegroundWindow;

use super::{Outcome, PresenceError};

/// Runs its closure when dropped, unless taken first.
struct OnDrop<F: FnOnce()>(Option<F>);

impl<F: FnOnce()> Drop for OnDrop<F> {
    fn drop(&mut self) {
        if let Some(run) = self.0.take() {
            run();
        }
    }
}

pub(super) async fn confirm(reason: &str) -> Result<Outcome, PresenceError> {
    let availability = UserConsentVerifier::CheckAvailabilityAsync()
        .map_err(system)?
        .await
        .map_err(system)?;
    if let Some(outcome) = unavailable(availability)? {
        return Ok(outcome);
    }
    // The window handle and the interop interface are bound to this thread, so neither lives
    // across an await.
    let operation = {
        // SAFETY: `GetForegroundWindow` takes nothing and returns a window handle or null.
        let window = unsafe { GetForegroundWindow() };
        if window.is_null() {
            return Err(PresenceError::NotShown);
        }
        let interop =
            match windows::core::factory::<UserConsentVerifier, IUserConsentVerifierInterop>() {
                Ok(interop) => interop,
                // Windows 10 has the verifier, but by its documentation not the interface a
                // desktop program asks it through: nothing this program can verify with.
                Err(error) if error.code() == E_NOINTERFACE => return Ok(Outcome::Unavailable),
                Err(error) => return Err(system(error)),
            };
        for_window(
            UserConsentVerifier::RequestVerificationAsync,
            &interop,
            HWND(window),
            &HSTRING::from(reason),
        )
        .map_err(system)?
    };
    let canceller = operation.clone();
    // Closes the dialog when the caller stops waiting.
    let mut cancel = OnDrop(Some(move || {
        let _ = canceller.Cancel();
    }));
    let result = operation.await;
    cancel.0 = None;
    verdict(result.map_err(system)?)
}

/// `RequestVerificationForWindowAsync`, answering with the operation type `_same_as` answers
/// with: `windows-future`'s `IAsyncOperation`, which this crate does not name.
fn for_window<T: Interface>(
    _same_as: fn(&HSTRING) -> windows::core::Result<T>,
    interop: &IUserConsentVerifierInterop,
    window: HWND,
    message: &HSTRING,
) -> windows::core::Result<T> {
    // SAFETY: `window` is a handle the system just returned; the call copies the message and
    // returns the operation for the interface `T` names.
    unsafe { interop.RequestVerificationForWindowAsync::<T>(window, message) }
}

/// `None` when Windows Hello can be asked.
fn unavailable(
    availability: UserConsentVerifierAvailability,
) -> Result<Option<Outcome>, PresenceError> {
    match availability {
        UserConsentVerifierAvailability::Available => Ok(None),
        UserConsentVerifierAvailability::DeviceBusy => Err(PresenceError::Busy),
        UserConsentVerifierAvailability::DeviceNotPresent
        | UserConsentVerifierAvailability::NotConfiguredForUser
        | UserConsentVerifierAvailability::DisabledByPolicy => Ok(Some(Outcome::Unavailable)),
        other => Err(PresenceError::System(io::Error::other(format!(
            "Windows Hello reported availability {}",
            other.0
        )))),
    }
}

fn verdict(result: UserConsentVerificationResult) -> Result<Outcome, PresenceError> {
    match result {
        UserConsentVerificationResult::Verified => Ok(Outcome::Verified),
        UserConsentVerificationResult::Canceled => Ok(Outcome::Cancelled),
        UserConsentVerificationResult::RetriesExhausted => Ok(Outcome::Failed),
        UserConsentVerificationResult::DeviceBusy => Err(PresenceError::Busy),
        UserConsentVerificationResult::DeviceNotPresent
        | UserConsentVerificationResult::NotConfiguredForUser
        | UserConsentVerificationResult::DisabledByPolicy => Ok(Outcome::Unavailable),
        other => Err(PresenceError::System(io::Error::other(format!(
            "Windows Hello answered {}",
            other.0
        )))),
    }
}

fn system(error: windows::core::Error) -> PresenceError {
    PresenceError::System(io::Error::other(error))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_what_windows_hello_answered() {
        assert_eq!(
            verdict(UserConsentVerificationResult::Verified).unwrap(),
            Outcome::Verified
        );
        assert_eq!(
            verdict(UserConsentVerificationResult::Canceled).unwrap(),
            Outcome::Cancelled
        );
        assert_eq!(
            verdict(UserConsentVerificationResult::RetriesExhausted).unwrap(),
            Outcome::Failed
        );
        assert!(matches!(
            verdict(UserConsentVerificationResult::DeviceBusy),
            Err(PresenceError::Busy)
        ));
        assert!(matches!(
            verdict(UserConsentVerificationResult(99)),
            Err(PresenceError::System(_))
        ));
        assert_eq!(
            unavailable(UserConsentVerifierAvailability::NotConfiguredForUser).unwrap(),
            Some(Outcome::Unavailable)
        );
        assert_eq!(
            unavailable(UserConsentVerifierAvailability::Available).unwrap(),
            None
        );
    }
}
