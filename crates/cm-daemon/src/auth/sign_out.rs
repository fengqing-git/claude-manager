//! Ending the sign-in on this computer: signing out here, or the server ending it, which also
//! says why on the sign-in screen until someone signs in again.

use cm_proto::SignInEnded;

use super::errors::ServerError;
use super::service::{Inner, Remote, Tokens, remove_quietly};

impl Remote {
    /// The server ended the session (signed out elsewhere, revoked, banned). The phones paired
    /// here are signed out with it (the server ends theirs, and the pairings go here), so the
    /// sign-in screen says so, and why, until someone signs in again.
    pub(super) async fn end_session(&self, why: &ServerError) {
        if !self.is_signed_in() {
            return;
        }
        let ended = SignInEnded {
            reason: super::ended::reason(why),
            phones: self.paired_phones().await,
        };
        tracing::warn!(
            code = why.code().unwrap_or_default(),
            reason = ?ended.reason,
            phones = ended.phones,
            "the account server ended the sign-in"
        );
        super::ended::save(&self.files.ended, &ended);
        self.sign_out_with(Some(ended)).await;
    }

    /// Forgets the sign-in on this computer.
    pub(super) async fn sign_out_locally(&self) {
        remove_quietly(&self.files.ended);
        self.sign_out_with(None).await;
    }

    async fn sign_out_with(&self, ended: Option<SignInEnded>) {
        *self.tokens.lock().await = Tokens::default();
        if let Err(error) = self.sessions.delete().await {
            tracing::warn!(error = %crate::errors::Chain(&error), "could not remove the stored sign-in");
        }
        remove_quietly(&self.files.state);
        remove_quietly(&self.files.avatar);
        {
            let mut inner = self.lock();
            let published = inner.published.take();
            // Announcements may have been only for who was signed in: the next sync asks anew.
            *inner = Inner {
                published,
                ended,
                ..Inner::default()
            };
        }
        self.publish();
        self.wake();
    }

    /// Counted before the pairings go, which follows the sign-out.
    async fn paired_phones(&self) -> u32 {
        match self.store.call(|store| store.remote_phones()).await {
            Ok(phones) => u32::try_from(phones.len()).unwrap_or(u32::MAX),
            Err(error) => {
                tracing::warn!(code = %error.code, "could not count the paired phones");
                0
            }
        }
    }
}
