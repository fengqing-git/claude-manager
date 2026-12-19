//! What the app may do when Claude Code asks whether to go on with a conversation another
//! account started: copy it only where both accounts are of one organization and the person
//! agreed for it. Whose the conversation is follows the rule 協作 takes conversations up by
//! (`chat::session_owner`).

use cm_model::InstanceId;
use cm_proto::ClaudeEngine;
use uuid::Uuid;

use super::Consents;
use crate::chat::session_owner::{self, Consent, Crossing, Login, Owners, Taker};
use crate::daemon::Daemon;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Standing {
    /// Both accounts are of `organization`, which the person agreed for: the app copies.
    Agreed { organization: Uuid },
    /// Both are of `organization`, which the person has not agreed for.
    NotAgreed { organization: Uuid },
    /// The accounts are of different organizations: never the app's to answer.
    OtherOrganization,
    /// Whose the conversation is, or whom Claude Code runs as, cannot be told here.
    Unknown,
}

impl Consent for Consents {
    fn has_agreed(&self, organization: Uuid) -> bool {
        Consents::has_agreed(self, organization)
    }
}

/// Agrees for every organization: what the rule would say were it only the consent missing.
struct Everyone;

impl Consent for Everyone {
    fn has_agreed(&self, _: Uuid) -> bool {
        true
    }
}

/// What the app may do about `session` of `account`, whose `claude` works with `engine`.
pub(crate) async fn standing(
    daemon: &Daemon,
    account: InstanceId,
    session: &str,
    engine: Option<ClaudeEngine>,
) -> Standing {
    let Some(owners) = session_owner::owners_here(daemon, account, session).await else {
        return Standing::Unknown;
    };
    let taker = Taker {
        account,
        choice: engine,
        last: engine,
    };
    let login = session_owner::login(daemon, taker, false).await;
    of(&owners, login, &Consents::new(daemon))
}

fn of(owners: &Owners, login: Option<Login>, consent: &dyn Consent) -> Standing {
    if let Crossing::Agreed { to, .. } = session_owner::judge(owners, login, false, consent) {
        return Standing::Agreed {
            organization: to.organization,
        };
    }
    if let Crossing::Agreed { to, .. } = session_owner::judge(owners, login, false, &Everyone) {
        return Standing::NotAgreed {
            organization: to.organization,
        };
    }
    let Some(login) = login else {
        return Standing::Unknown;
    };
    let is_other = owners
        .logins
        .iter()
        .map(|owner| owner.organization)
        .chain(owners.organizations.iter().copied())
        .any(|organization| organization != login.organization);
    if is_other {
        Standing::OtherOrganization
    } else {
        Standing::Unknown
    }
}

#[cfg(test)]
mod tests;
