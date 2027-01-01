//! How a turn, and a run, ends where the lead is an account's Antigravity: judged as a member's is
//! (`engine::account::antigravity`). What the service turned down is not tried again by itself:
//! the person has it go on, or another lead card does.

use cm_proto::ProviderSignIn;
use jiff::Timestamp;

use super::super::limits::{self, Trouble};
use super::{Follow, Next};
use crate::crew::engine::{Failure, account_antigravity};

impl Follow<'_> {
    /// What of a turn that failed keeps it from going on, and until when.
    pub(super) fn antigravity_trouble(
        &self,
        failure: &Failure,
    ) -> Option<(Trouble, Option<Timestamp>)> {
        let quota = self
            .daemon()
            .and_then(|daemon| daemon.antigravity.quota(self.started.lead.account));
        limits::of_antigravity(failure, quota.as_ref(), self.has_agy_key())
    }

    /// Whether it goes by an API key.
    pub(super) fn has_agy_key(&self) -> bool {
        let status = self
            .daemon()
            .and_then(|daemon| daemon.antigravity.status(self.started.lead.account));
        status.is_some_and(|status| matches!(status.sign_in, ProviderSignIn::ApiKey { .. }))
    }

    /// The conversation ended without the daemon ending it.
    pub(super) async fn antigravity_ended(&mut self) -> Next {
        self.ended_as(|daemon, ended| {
            let agy = &daemon.antigravity;
            let (status, quota) = (agy.status(ended.account), agy.quota(ended.account));
            account_antigravity::of_ended(
                &ended.conversation,
                ended.failure,
                status.as_ref(),
                quota.as_ref(),
                ended.went_live,
            )
        })
        .await
    }

    /// As many of its account's conversations are at work as may be: the goal waits for a place
    /// with this lead, which goes on as it is.
    pub(super) fn waits_for_place(&mut self) -> Next {
        self.leads.book.found_no_place(self.key(), Timestamp::now());
        let unfinished = self.unfinished();
        Next::Again(unfinished.or_else(|| self.started.handover.take()))
    }
}
