//! New work is handed out in teams only (`docs/role-teams.md`, decision of 2026-11-27): no
//! account hands out new tasks with its own `team` tools, `team.create` or a `team.set` that
//! turns its old 協作 on, whether or not a team was made from it (`teams.from_account`), and
//! even once that team is deleted. The old tools stay only while an account's old tasks
//! (舊任務) have not finished, to accept, answer or send them back.

use cm_model::InstanceId;
use cm_proto::Team as RoleTeam;

use crate::team::Team;
use crate::team::board::is_finished;
use crate::team::roles::place::QueueKey;
use crate::team::stream;

impl Team {
    /// The team the account's old 協作 became, if any.
    pub(in crate::team) async fn team_from(&self, account: InstanceId) -> Option<RoleTeam> {
        self.role_teams()
            .await
            .into_iter()
            .find(|team| team.from_account == Some(account))
    }

    /// Whether the account has old tasks of its own queue that have not finished.
    pub(in crate::team) fn has_open_old_tasks(&self, account: InstanceId) -> bool {
        let queue = QueueKey::Leader(account);
        self.board()
            .entries()
            .any(|entry| queue.holds(&entry.job) && !is_finished(entry.job.state))
    }

    /// The account's own `team` tools stay open while it still has old tasks to finish. (Tests
    /// that still hand out work the old way keep them for accounts without a team made from
    /// their 協作.)
    pub(in crate::team) async fn keeps_old_tools(&self, account: InstanceId) -> Result<(), String> {
        let team = self.team_from(account).await;
        if self.has_open_old_tasks(account) || (self.allows_old_work() && team.is_none()) {
            return Ok(());
        }
        Err(format!(
            "{}; this account's old tasks have all finished",
            handed_out_in(team.as_ref())
        ))
    }

    /// New tasks are handed out in teams only (decision of 2026-11-27): the old way finishes
    /// old tasks and makes none, whether or not a team was made from the account's 協作 and
    /// even once that team is deleted.
    pub(in crate::team) async fn refuses_old_tasks(
        &self,
        account: InstanceId,
    ) -> Result<(), String> {
        let team = self.team_from(account).await;
        if self.allows_old_work() && team.is_none() {
            return Ok(());
        }
        Err(format!(
            "{}; these tools only finish this account's old tasks (accept, answer, send back)",
            handed_out_in(team.as_ref())
        ))
    }
}

/// Where new tasks go now.
fn handed_out_in(team: Option<&RoleTeam>) -> String {
    let Some(team) = team else {
        return "tasks are now handed out in teams: a team's lead (監工) gives them to its roles \
                in the Collaboration page of Claude Manager"
            .to_owned();
    };
    let name = team.name.as_deref().map_or_else(
        || "this account's team".to_owned(),
        |name| format!("the team {}", stream::clean(name, 64)),
    );
    format!(
        "tasks are now handed out in {name}: its lead (監工) gives them to the team's roles in \
         the Collaboration page of Claude Manager"
    )
}
