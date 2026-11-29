//! Deleting a role (`teams.removeRole`, part A) while tasks may be handed to it: the check that
//! it has no unfinished task and the deletion are one step. While the role is being deleted,
//! nothing hands a task to it (`create_role_tasks`, `update_task` to another role), and each
//! of those checks, with the board held, that the role still exists.

use super::super::Team;
use super::super::board::is_finished;
use super::place::role_of;

/// Held while a role is deleted; lets it be handed tasks again if the deletion failed.
pub(crate) struct RoleClosing<'a> {
    team: &'a Team,
    key: (String, String),
}

impl Drop for RoleClosing<'_> {
    fn drop(&mut self) {
        self.team.board().closing_roles_remove(&self.key);
    }
}

impl Team {
    /// Starts deleting `role` of `team`: refused with how many of its tasks are unfinished.
    pub(crate) fn close_role(&self, team: &str, role: &str) -> Result<RoleClosing<'_>, usize> {
        let mut board = self.board();
        let unfinished = board
            .entries()
            .filter(|entry| {
                role_of(&entry.job) == Some((team, role)) && !is_finished(entry.job.state)
            })
            .count();
        if unfinished > 0 {
            return Err(unfinished);
        }
        let key = (team.to_owned(), role.to_owned());
        board.closing_roles_insert(key.clone());
        Ok(RoleClosing { team: self, key })
    }

    /// Whether a task may still go to `role` of `team`, with the board held: it is not being
    /// deleted, and the teams as they are now still have it. Without the daemon's teams
    /// (tests) only the first is known.
    pub(in crate::team) fn may_hand_to_role(
        &self,
        board: &super::super::board::Board,
        team: &str,
        role: &str,
    ) -> Result<(), String> {
        let is_there = self.linux.teams().is_none_or(|teams| {
            teams
                .get(team)
                .is_some_and(|found| found.roles.iter().any(|found| found.id == role))
        });
        if board.is_role_closing(team, role) || !is_there {
            return Err("that role is being removed from the team, or was".into());
        }
        Ok(())
    }
}
