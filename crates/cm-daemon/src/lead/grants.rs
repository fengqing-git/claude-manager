//! Which 監工 runs may use their team's tools (`builtin:team/lead/<team>`). Each run holds a
//! grant, gone when the run ends. The hub admits a connection only from the account that runs
//! the goal now, to its team, from that run's own Claude Code: the session it started with or
//! one `/clear` moved it to, as the connection's `caller` says. A connection without one (an
//! older Linux) is refused. Each call checks the grant again, and connections end once it goes.
//!
//! Nothing secret goes into the account's Linux: whatever runs there as the account could read
//! a token from the MCP config or the command line, so the run's session is the check.

use std::collections::HashMap;
use std::sync::{Mutex, MutexGuard, PoisonError};

use cm_model::InstanceId;
use tokio_util::sync::CancellationToken;

use crate::team::{LEAD_SERVER_PREFIX, LeadAdmission, LeadCaller, lead_server};

/// Sessions one run may be known by at most: the one it started with and `/clear`s after.
const MAX_SESSIONS: usize = 64;

#[derive(Debug)]
struct Grant {
    instance: InstanceId,
    caller: LeadCaller,
    /// Every session the run had, the one it started with first.
    sessions: Vec<String>,
    revoked: CancellationToken,
}

#[derive(Default)]
struct Table {
    next: u64,
    grants: HashMap<u64, Grant>,
}

#[derive(Default)]
pub(super) struct Grants(Mutex<Table>);

/// A run's hold on the tools: its server id, and the grant to give back.
pub(super) struct Granted {
    pub(super) server: String,
    pub(super) id: u64,
}

const REFUSED: &str = "the team's lead tools are not open to this connection";

impl Grants {
    fn lock(&self) -> MutexGuard<'_, Table> {
        self.0.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// A grant for a run of `caller`'s goal by `instance`, in session `caller.session`.
    pub(super) fn grant(&self, instance: InstanceId, caller: LeadCaller) -> Granted {
        let server = lead_server(&caller.team);
        let mut table = self.lock();
        table.next += 1;
        let id = table.next;
        let grant = Grant {
            instance,
            sessions: vec![caller.session.clone()],
            caller,
            revoked: CancellationToken::new(),
        };
        table.grants.insert(id, grant);
        Granted { server, id }
    }

    pub(super) fn revoke(&self, id: u64) {
        if let Some(grant) = self.lock().grants.remove(&id) {
            grant.revoked.cancel();
        }
    }

    /// The run's conversation is `session` now (`/clear`).
    pub(super) fn rename(&self, id: u64, session: &str) {
        if let Some(grant) = self.lock().grants.get_mut(&id) {
            grant.caller.session = session.to_owned();
            if !grant.sessions.iter().any(|known| known == session) {
                grant.sessions.push(session.to_owned());
                let extra = grant.sessions.len().saturating_sub(MAX_SESSIONS);
                // The one it started with stays: its tools' connections name it.
                grant
                    .sessions
                    .drain(1..=extra.min(grant.sessions.len() - 1));
            }
        }
    }

    /// Every grant of `goal` goes, as its team or the goal itself does.
    pub(super) fn revoke_goal(&self, goal: &str) {
        self.lock().grants.retain(|_, grant| {
            let is_kept = grant.caller.goal != goal;
            if !is_kept {
                grant.revoked.cancel();
            }
            is_kept
        });
    }

    /// See [`crate::team::LeadGate::admits_lead_server`].
    pub(super) fn admits(
        &self,
        instance: InstanceId,
        server: &str,
        session: Option<&str>,
    ) -> Result<LeadAdmission, String> {
        let refused = || REFUSED.to_owned();
        let team = server
            .strip_prefix(LEAD_SERVER_PREFIX)
            .filter(|team| cm_proto::is_team_id(team))
            .ok_or_else(refused)?;
        let session = session.ok_or_else(|| {
            "the team's lead tools need a newer Claude Manager in this account's Linux; restart the account".to_owned()
        })?;
        let table = self.lock();
        let (id, grant) = table
            .grants
            .iter()
            .find(|(_, grant)| {
                grant.instance == instance
                    && grant.caller.team == team
                    && grant
                        .sessions
                        .iter()
                        .any(|known| known.eq_ignore_ascii_case(session))
            })
            .ok_or_else(refused)?;
        Ok(LeadAdmission {
            caller: grant.caller.clone(),
            grant: *id,
            revoked: grant.revoked.clone(),
        })
    }

    /// See [`crate::team::LeadGate::lead_caller`].
    pub(super) fn caller(&self, instance: InstanceId, id: u64) -> Option<LeadCaller> {
        self.lock()
            .grants
            .get(&id)
            .filter(|grant| grant.instance == instance)
            .map(|grant| grant.caller.clone())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const STARTED: &str = "0b7c6f2e-8d1a-4c3b-9e5f-1a2b3c4d5e6f";
    const CLEARED: &str = "1c8d7a3f-9e2b-4d4c-8f60-2b3c4d5e6f70";
    const OTHER: &str = "2d9e8b40-af3c-4e5d-9071-3c4d5e6f7081";

    fn caller(team: &str) -> LeadCaller {
        LeadCaller {
            team: team.into(),
            goal: "oabc12".into(),
            session: STARTED.into(),
        }
    }

    #[test]
    fn admits_only_the_runs_own_account_team_and_session() {
        let grants = Grants::default();
        let (work, other) = (InstanceId::generate(), InstanceId::generate());
        let granted = grants.grant(work, caller("gabc12"));
        assert_eq!(granted.server, "builtin:team/lead/gabc12");
        let admitted = grants.admits(work, &granted.server, Some(STARTED)).unwrap();
        assert_eq!(admitted.caller, caller("gabc12"));
        assert!(
            grants
                .admits(other, &granted.server, Some(STARTED))
                .is_err(),
            "another account"
        );
        assert!(
            grants
                .admits(work, "builtin:team/lead/gxyz99", Some(STARTED))
                .is_err(),
            "another team"
        );
        assert!(
            grants.admits(work, &granted.server, Some(OTHER)).is_err(),
            "another conversation in the same Linux"
        );
        let missing = grants.admits(work, &granted.server, None).unwrap_err();
        assert!(missing.contains("newer"), "{missing}");
        assert!(grants.admits(work, "builtin:team", Some(STARTED)).is_err());
        assert!(
            grants
                .admits(work, "builtin:team/lead/../x", Some(STARTED))
                .is_err()
        );
        grants.revoke(granted.id);
        assert!(
            grants.admits(work, &granted.server, Some(STARTED)).is_err(),
            "revoked"
        );
        assert!(admitted.revoked.is_cancelled(), "its connections end");
        assert_eq!(grants.caller(work, admitted.grant), None);
    }

    #[test]
    fn a_clear_moves_the_run_on_and_keeps_its_first_session() {
        let grants = Grants::default();
        let work = InstanceId::generate();
        let granted = grants.grant(work, caller("gabc12"));
        grants.rename(granted.id, CLEARED);
        let admitted = grants.admits(work, &granted.server, Some(CLEARED)).unwrap();
        assert_eq!(admitted.caller.session, CLEARED);
        assert!(
            grants.admits(work, &granted.server, Some(STARTED)).is_ok(),
            "a connection names the session its Claude Code started with"
        );
        assert_eq!(
            grants.caller(work, granted.id).unwrap().session,
            CLEARED,
            "each call speaks for the conversation it is in now"
        );
        assert_eq!(grants.caller(InstanceId::generate(), granted.id), None);
    }

    #[test]
    fn a_goal_that_goes_takes_its_grants() {
        let grants = Grants::default();
        let work = InstanceId::generate();
        let granted = grants.grant(work, caller("gabc12"));
        let admitted = grants.admits(work, &granted.server, Some(STARTED)).unwrap();
        grants.revoke_goal("oabc12");
        assert!(grants.admits(work, &granted.server, Some(STARTED)).is_err());
        assert!(admitted.revoked.is_cancelled());
    }
}
