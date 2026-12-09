//! What clients see (`AuthStatus`) and what may start, both read from the same state. Being
//! signed in is all that is checked here: once signed in, the app works for as long as the
//! server can't be reached.

use cm_proto::{ApiError, AuthState, AuthStatus, AuthUser, ServerInfo};

use super::errors;
use super::service::{Inner, Remote};

pub(super) fn state(inner: &Inner) -> AuthState {
    if inner.signed_in {
        AuthState::SignedIn
    } else {
        AuthState::SignedOut
    }
}

/// Whether accounts may start now, and if not, why.
pub(super) fn permit(inner: &Inner) -> Result<(), ApiError> {
    if inner.signed_in {
        Ok(())
    } else {
        Err(errors::auth_required())
    }
}

impl Remote {
    pub(super) fn status(&self) -> AuthStatus {
        let web_sign_in = self.web.status();
        let inner = self.lock();
        let config = self.http.config();
        let server = ServerInfo {
            url: config.display_url(),
            turnstile_url: config.turnstile_url().to_string(),
        };
        let mut status = AuthStatus {
            state: state(&inner),
            user: None,
            offline_since: None,
            server,
            announcements: inner.announcements.clone(),
            web_sign_in: None,
            ended: None,
        };
        if !inner.signed_in {
            status.web_sign_in = web_sign_in;
            status.ended = inner.ended;
            return status;
        }
        status.offline_since = inner.offline_since;
        status.user = inner.me.as_ref().map(|me| AuthUser {
            id: me.id.clone(),
            email: me.email.clone(),
            username: me.username.clone(),
            avatar: inner.avatar.as_ref().map(|cached| cached.data_url.clone()),
        });
        status
    }

    pub(super) fn permit(&self) -> Result<(), ApiError> {
        permit(&self.lock())
    }
}

#[cfg(test)]
mod tests {
    use cm_proto::ErrorCode;
    use jiff::Timestamp;

    use super::*;

    #[test]
    fn signed_out_people_may_start_nothing() {
        let inner = Inner::default();
        assert_eq!(state(&inner), AuthState::SignedOut);
        assert_eq!(permit(&inner).unwrap_err().code, ErrorCode::AuthRequired);
    }

    #[test]
    fn signed_in_people_may_start_anything_even_offline() {
        let inner = Inner {
            signed_in: true,
            offline_since: Some(Timestamp::UNIX_EPOCH),
            ..Inner::default()
        };
        assert_eq!(state(&inner), AuthState::SignedIn);
        assert!(permit(&inner).is_ok());
    }
}
