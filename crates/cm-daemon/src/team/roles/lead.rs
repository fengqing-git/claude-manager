//! 監工's `team` server (`docs/role-teams.md`〈MCP 工具〉): a team's main conversation reaches
//! it as `builtin:team/lead/<team>`. Part C keeps a grant for each lead run (gone when the run
//! ends) and says who a connection speaks for ([`LeadGate`]): the account that runs the goal
//! now, from that run's own Claude Code session. Every call checks the grant again, and a
//! connection ends once its grant goes. The tools themselves are here (`lead_tools`).

use std::sync::{Arc, OnceLock};

use async_trait::async_trait;
use cm_model::InstanceId;
use serde_json::Value;
use tokio_util::sync::CancellationToken;

use super::super::Team;
use crate::mcp::GuestPipe;
use crate::mcp::builtin_rpc::{self, Settings};

/// A 監工 run connects to `builtin:team/lead/<team>`.
pub(crate) const LEAD_SERVER_PREFIX: &str = "builtin:team/lead/";

/// The server id of a 監工 run of `team`, for `SessionRequest::lead_tools`. It holds nothing
/// secret: anything in the account's Linux can read it.
#[allow(
    dead_code,
    reason = "part C's 監工 runs (crate::lead) make their server ids with it"
)]
pub(crate) fn lead_server(team: &str) -> String {
    format!("{LEAD_SERVER_PREFIX}{team}")
}

/// Who a 監工 connection speaks for, as part C admitted it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct LeadCaller {
    pub(crate) team: String,
    pub(crate) goal: String,
    /// The goal's Claude Code session: where its tasks' news goes.
    pub(crate) session: String,
}

/// A connection part C let in: whom it speaks for now, the grant every call checks again, and
/// what fires once that grant is gone.
#[derive(Debug, Clone)]
pub(crate) struct LeadAdmission {
    pub(crate) caller: LeadCaller,
    pub(crate) grant: u64,
    pub(crate) revoked: CancellationToken,
}

/// Part C's side of 監工's connections.
pub(crate) trait LeadGate: Send + Sync {
    /// Checks a connection from `instance`'s Linux to `server` (a [`lead_server`] id) by the
    /// Claude Code conversation `session`: a run of that team, by the account that runs the
    /// goal now, in that run's own conversation. Refused without `session`.
    fn admits_lead_server(
        &self,
        instance: InstanceId,
        server: &str,
        session: Option<&str>,
    ) -> Result<LeadAdmission, String>;

    /// Whom grant `grant` of `instance` speaks for now, while it lasts.
    fn lead_caller(&self, instance: InstanceId, grant: u64) -> Option<LeadCaller>;

    /// Whether `session` is a team goal's main conversation, which part C keeps and tells.
    fn is_goal_session(&self, session: &str) -> bool;

    /// The goals (team, goal) whose main conversation `account` runs now.
    fn led_goals(&self, account: InstanceId) -> Vec<(String, String)>;
}

#[derive(Default)]
pub(in crate::team) struct Gate(OnceLock<Arc<dyn LeadGate>>);

const CLOSED: &str = "the team's lead tools are not open to this connection";

impl Team {
    /// Part C binds its gate once, as the daemon starts.
    #[allow(dead_code, reason = "part C (crate::lead) binds its gate as it starts")]
    pub(crate) fn bind_leads(&self, gate: Arc<dyn LeadGate>) {
        let _ = self.roles.leads.0.set(gate);
    }

    /// See [`LeadGate::admits_lead_server`]; refused while no gate is bound.
    pub(crate) fn admits_lead_server(
        &self,
        instance: InstanceId,
        server: &str,
        session: Option<&str>,
    ) -> Result<LeadAdmission, String> {
        match self.roles.leads.0.get() {
            Some(gate) => gate.admits_lead_server(instance, server, session),
            None => Err(CLOSED.into()),
        }
    }

    /// See [`LeadGate::lead_caller`].
    fn lead_caller(&self, instance: InstanceId, grant: u64) -> Option<LeadCaller> {
        self.roles.leads.0.get()?.lead_caller(instance, grant)
    }

    /// See [`LeadGate::led_goals`].
    pub(in crate::team) fn led_goals(&self, account: InstanceId) -> Vec<(String, String)> {
        self.roles
            .leads
            .0
            .get()
            .map(|gate| gate.led_goals(account))
            .unwrap_or_default()
    }

    /// Part C's main conversations changed hands: the members' view says so.
    pub(crate) fn leads_changed(self: &Arc<Self>) {
        let team = Arc::clone(self);
        tokio::spawn(async move { team.tell_workers().await });
    }

    /// See [`LeadGate::is_goal_session`].
    pub(in crate::team) fn is_goal_session(&self, session: &str) -> bool {
        self.roles
            .leads
            .0
            .get()
            .is_some_and(|gate| gate.is_goal_session(session))
    }
}

const SETTINGS: Settings = Settings {
    name: "cm-team",
    instructions: super::lead_tools::INSTRUCTIONS,
    // create_tasks carries at most 512 KiB of text, each byte at most 6 once escaped.
    max_line: 4 * 1024 * 1024,
    max_calls: 8,
    busy: "too many team tool calls at once",
};

/// Serves one connection of 監工 `admission`, run by `instance`'s Claude Code, until it ends,
/// `cancel` fires or its grant goes.
pub(crate) async fn serve(
    team: Arc<Team>,
    instance: InstanceId,
    admission: LeadAdmission,
    pipe: GuestPipe,
    cancel: CancellationToken,
) {
    tracing::debug!(%instance, team = admission.caller.team, "lead team MCP connection opened");
    let ends = cancel.child_token();
    let revoked = admission.revoked.clone();
    let watched = ends.clone();
    tokio::spawn(async move {
        tokio::select! {
            () = revoked.cancelled() => watched.cancel(),
            () = watched.cancelled() => {}
        }
    });
    let tools = Arc::new(LeadTools {
        team,
        grant: admission.grant,
        lead: super::lead_tools::Lead {
            account: instance,
            caller: admission.caller,
        },
    });
    builtin_rpc::serve(&SETTINGS, tools, pipe, ends.clone()).await;
    ends.cancel();
    tracing::debug!(%instance, "lead team MCP connection closed");
}

struct LeadTools {
    team: Arc<Team>,
    grant: u64,
    lead: super::lead_tools::Lead,
}

#[async_trait]
impl builtin_rpc::Tools for LeadTools {
    fn definitions(&self) -> Value {
        super::lead_tools::definitions()
    }

    /// Only while the run still holds its grant, as whom it speaks for now (`/clear` moves
    /// the goal's conversation).
    async fn call(&self, name: String, arguments: Value) -> Value {
        let Some(caller) = self.team.lead_caller(self.lead.account, self.grant) else {
            return builtin_rpc::answer(Err(
                "this conversation no longer runs the team's goal; its lead tools are closed"
                    .into(),
            ));
        };
        let lead = super::lead_tools::Lead {
            account: self.lead.account,
            caller,
        };
        super::lead_tools::call(&self.team, &lead, &name, arguments).await
    }
}
