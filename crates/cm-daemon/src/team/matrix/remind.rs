//! What `create_tasks` tells 監工 when the platforms its tasks must work on are not checked at
//! the end (`docs/team-dispatch.md`〈`linux_and_mac`〉): once per goal and platform, while the
//! daemon runs.

use cm_proto::TaskPlatform;

use super::cells;
use crate::team::Team;
use crate::teams::convert::word;

impl Team {
    /// For tasks of `goal` in `repository` that must work on `platforms`: a sentence for each
    /// platform the goal's final acceptance checks nothing on and 監工 has not heard about yet.
    /// Nothing for a repository the goal's matrix does not belong to.
    pub(in crate::team) async fn matrix_reminder(
        &self,
        goal: &str,
        repository: &str,
        platforms: impl IntoIterator<Item = TaskPlatform>,
    ) -> Option<String> {
        let mut wanted = Vec::new();
        for platform in platforms {
            for one in cells::platforms_of(platform) {
                if !wanted.contains(one) {
                    wanted.push(*one);
                }
            }
        }
        if wanted.is_empty() {
            return None;
        }
        let record = self.goal_record(goal).await?;
        if self.goal_repository(&record).await != repository {
            return None;
        }
        let list = self.project_checks(&record.team, repository).await;
        let matrix = self.matrix_cells(goal, repository).await;
        let covered = cells::covered(&list, &matrix, &crate::teams::matrix::runnable_platforms());
        wanted.retain(|platform| !covered.contains(platform));
        let unheard = self.integration.matrices.not_told(goal, wanted);
        let said: Vec<String> = unheard
            .iter()
            .map(|platform| {
                format!(
                    "This goal's acceptance matrix has no {} cell: use set_matrix so the end \
                     result is checked there too.",
                    word(platform)
                )
            })
            .collect();
        (!said.is_empty()).then(|| said.join(" "))
    }
}
