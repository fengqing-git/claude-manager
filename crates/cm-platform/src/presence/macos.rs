//! LocalAuthentication on a thread of its own: an `LAContext` stays on the thread that made it,
//! its reply comes on a private queue of the framework, and invalidating it closes the dialog.
#![allow(unsafe_code)]

use std::io;
use std::sync::mpsc;
use std::thread;
use std::time::Duration;

use block2::RcBlock;
use objc2::msg_send;
use objc2::rc::Retained;
use objc2::runtime::{AnyClass, AnyObject, Bool};
use objc2_foundation::{NSError, NSString};
use tokio::sync::oneshot;

use super::{Outcome, PresenceError};

/// `LAPolicyDeviceOwnerAuthentication`: Touch ID or Apple Watch, else the login password.
const DEVICE_OWNER_AUTHENTICATION: isize = 2;
const ERROR_DOMAIN: &str = "com.apple.LocalAuthentication";
/// `LAError` codes, from `LAPublicDefines.h`.
const AUTHENTICATION_FAILED: isize = -1;
const USER_CANCEL: isize = -2;
const USER_FALLBACK: isize = -3;
const SYSTEM_CANCEL: isize = -4;
const PASSCODE_NOT_SET: isize = -5;
const BIOMETRY_LOCKOUT: isize = -8;
const APP_CANCEL: isize = -9;
const NOT_INTERACTIVE: isize = -1004;
/// How long an invalidated context has to send its last reply.
const CANCEL_GRACE: Duration = Duration::from_secs(2);

#[link(name = "LocalAuthentication", kind = "framework")]
unsafe extern "C" {}

/// An `NSError` reduced to what decides the outcome.
#[derive(Debug, Clone, PartialEq, Eq)]
struct Failure {
    domain: String,
    code: isize,
}

enum Message {
    Reply(Result<(), Failure>),
    Cancel,
}

/// Closes the dialog when the caller stops waiting.
struct CancelOnDrop(mpsc::Sender<Message>);

impl Drop for CancelOnDrop {
    fn drop(&mut self) {
        let _ = self.0.send(Message::Cancel);
    }
}

pub(super) async fn confirm(reason: &str) -> Result<Outcome, PresenceError> {
    let (messages, inbox) = mpsc::channel();
    let (answer, answered) = oneshot::channel();
    let replies = messages.clone();
    let reason = reason.to_owned();
    thread::Builder::new()
        .name("cm-presence".to_owned())
        .spawn(move || {
            let _ = answer.send(ask(&reason, replies, &inbox));
        })
        .map_err(PresenceError::System)?;
    let _cancel = CancelOnDrop(messages);
    answered.await.unwrap_or_else(|_| {
        Err(PresenceError::System(io::Error::other(
            "the verification thread ended without an answer",
        )))
    })
}

fn ask(
    reason: &str,
    replies: mpsc::Sender<Message>,
    inbox: &mpsc::Receiver<Message>,
) -> Result<Outcome, PresenceError> {
    objc2::rc::autoreleasepool(|_| {
        let class = AnyClass::get(c"LAContext").ok_or_else(|| {
            PresenceError::System(io::Error::other("LocalAuthentication is not available"))
        })?;
        // SAFETY: `+[LAContext new]` takes nothing and returns a new context the caller owns.
        let context: Retained<AnyObject> = unsafe { msg_send![class, new] };
        // SAFETY: `-canEvaluatePolicy:error:` takes an `LAPolicy` (NSInteger) and an error out
        // parameter, and returns BOOL; the macro checks the BOOL and keeps the error.
        let checked: Result<(), Retained<NSError>> = unsafe {
            msg_send![&*context, canEvaluatePolicy: DEVICE_OWNER_AUTHENTICATION, error: _]
        };
        if let Err(error) = checked {
            return outcome(Err(failure(&error)));
        }
        let block = RcBlock::new(move |success: Bool, error: *mut NSError| {
            // SAFETY: the framework passes nil or an error that lives for this call.
            let error = unsafe { error.as_ref() };
            let reply = match (success.as_bool(), error) {
                (true, _) => Ok(()),
                (false, Some(error)) => Err(failure(error)),
                (false, None) => Err(Failure {
                    domain: ERROR_DOMAIN.to_owned(),
                    code: AUTHENTICATION_FAILED,
                }),
            };
            let _ = replies.send(Message::Reply(reply));
        });
        let reason = NSString::from_str(reason);
        // SAFETY: `-evaluatePolicy:localizedReason:reply:` takes an `LAPolicy`, a non-empty
        // NSString (checked by the caller) and a block of `(BOOL, NSError *)`, which the
        // framework copies; it returns at once and replies later.
        let _: () = unsafe {
            msg_send![
                &*context,
                evaluatePolicy: DEVICE_OWNER_AUTHENTICATION,
                localizedReason: &*reason,
                reply: &*block
            ]
        };
        wait(&context, inbox)
    })
}

/// The reply, or, once the caller stops waiting, the context invalidated.
fn wait(context: &AnyObject, inbox: &mpsc::Receiver<Message>) -> Result<Outcome, PresenceError> {
    match inbox.recv() {
        Ok(Message::Reply(reply)) => outcome(reply),
        Ok(Message::Cancel) | Err(_) => {
            // SAFETY: `-invalidate` takes nothing; a pending evaluation then fails with
            // `LAErrorAppCancel`, and the context is not used again.
            let _: () = unsafe { msg_send![context, invalidate] };
            let _ = inbox.recv_timeout(CANCEL_GRACE);
            Ok(Outcome::Cancelled)
        }
    }
}

fn failure(error: &NSError) -> Failure {
    Failure {
        domain: error.domain().to_string(),
        code: error.code(),
    }
}

fn outcome(reply: Result<(), Failure>) -> Result<Outcome, PresenceError> {
    let failure = match reply {
        Ok(()) => return Ok(Outcome::Verified),
        Err(failure) => failure,
    };
    if failure.domain != ERROR_DOMAIN {
        return Err(unexpected(&failure));
    }
    match failure.code {
        USER_CANCEL | SYSTEM_CANCEL | APP_CANCEL | USER_FALLBACK => Ok(Outcome::Cancelled),
        AUTHENTICATION_FAILED | BIOMETRY_LOCKOUT => Ok(Outcome::Failed),
        PASSCODE_NOT_SET => Ok(Outcome::Unavailable),
        NOT_INTERACTIVE => Err(PresenceError::NotShown),
        _ => Err(unexpected(&failure)),
    }
}

fn unexpected(failure: &Failure) -> PresenceError {
    PresenceError::System(io::Error::other(format!(
        "LocalAuthentication answered {} {}",
        failure.domain, failure.code
    )))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn local(code: isize) -> Result<(), Failure> {
        Err(Failure {
            domain: ERROR_DOMAIN.to_owned(),
            code,
        })
    }

    #[test]
    fn reads_what_local_authentication_answered() {
        assert_eq!(outcome(Ok(())).unwrap(), Outcome::Verified);
        for code in [USER_CANCEL, SYSTEM_CANCEL, APP_CANCEL, USER_FALLBACK] {
            assert_eq!(outcome(local(code)).unwrap(), Outcome::Cancelled);
        }
        for code in [AUTHENTICATION_FAILED, BIOMETRY_LOCKOUT] {
            assert_eq!(outcome(local(code)).unwrap(), Outcome::Failed);
        }
        assert_eq!(
            outcome(local(PASSCODE_NOT_SET)).unwrap(),
            Outcome::Unavailable
        );
        assert!(matches!(
            outcome(local(NOT_INTERACTIVE)),
            Err(PresenceError::NotShown)
        ));
    }

    #[test]
    fn never_reads_an_unknown_answer_as_unavailable() {
        assert!(matches!(outcome(local(-10)), Err(PresenceError::System(_))));
        let other = Err(Failure {
            domain: "NSCocoaErrorDomain".to_owned(),
            code: PASSCODE_NOT_SET,
        });
        assert!(matches!(outcome(other), Err(PresenceError::System(_))));
    }
}
