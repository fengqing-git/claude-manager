//! What a task says about its work, checked as `team.update` takes it from the app exactly as
//! 監工's tools take it (`roles::create::work`): bounded, areas only ever compared, checks
//! only ids the project allows, and a platform this computer can serve.

use std::path::Path;

use cm_proto::TeamWork;

use super::super::Team;
use super::super::roles::create::{conflicts, work};
use super::super::roles::place::QueueKey;

impl Team {
    /// `work` for task `id` of `team` working in `repository`, its areas in their plain form
    /// and the tasks it names as never meeting its changes by id; or why it is refused.
    pub(in crate::team) async fn checked_work(
        &self,
        id: &str,
        team: &str,
        repository: Option<&Path>,
        work: TeamWork,
    ) -> Result<TeamWork, String> {
        let mut work = work::checked(work)?;
        // Nobody here could ever take it (`docs/team-dispatch.md`〈平台〉).
        if let Some(refusal) = super::platform::unserved(
            work.platform.unwrap_or_default(),
            crate::teams::profiles::this_platform(),
        ) {
            return Err(refusal);
        }
        if !work.no_conflict_with.is_empty() {
            let repository = repository.map(|found| found.display().to_string());
            let board = self.board();
            let named = conflicts::resolve(
                &board,
                &QueueKey::Team(team.to_owned()),
                repository.as_deref().unwrap_or_default(),
                None,
                &[],
                &work.no_conflict_with,
            )?;
            work.no_conflict_with = conflicts::ids(&named, &[], id);
        }
        if !work.checks.is_empty() {
            let allowed = match repository {
                Some(repository) => self.allowed_checks(team, repository).await,
                None => Vec::new(),
            };
            let allowed: Vec<&str> = allowed.iter().map(String::as_str).collect();
            work::allowed(&work, &allowed)?;
        }
        Ok(work)
    }
}
