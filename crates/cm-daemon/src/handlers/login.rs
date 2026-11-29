//! `login.*`: giving up on a pending sign-in.

use cm_proto::{ApiError, LoginOutcome, LoginTarget};

use crate::daemon::Daemon;

pub(crate) fn dismiss(daemon: &Daemon, params: LoginTarget) -> Result<(), ApiError> {
    let logins = &daemon.logins;
    // Already over: dismissing it again changes nothing.
    if logins.finish(params.request_id, LoginOutcome::Dismissed)
        || logins.has_ended(params.request_id)
    {
        Ok(())
    } else {
        Err(ApiError::not_found("sign-in", params.request_id))
    }
}
