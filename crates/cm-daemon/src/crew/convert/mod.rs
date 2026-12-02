//! The old teams become the crew's (`docs/crew.md`〈舊資料〉), once, as the daemon first starts
//! after `0064_crew.sql`: everything in one step, so that a conversion cut short is made again
//! whole. Nothing old is changed. From then on the old scheduling leaves those teams alone
//! ([`super::Crew::converted`]).

mod fit;
mod names;
mod notes;
mod plan;

use std::collections::HashMap;
use std::path::{Path, PathBuf};

use cm_model::Language;
use cm_proto::{ApiError, TeamRoleAvatar};
use cm_store::TeamRecord;
use jiff::Timestamp;

pub(super) use self::names::preset_name;
use super::Crew;
use super::board::Task;
use super::board::record::from_json;
use crate::store_handle::StoreHandle;
use crate::teams::picture;

/// What the old tables hold.
pub(super) struct Old {
    teams: Vec<TeamRecord>,
    /// Team memory by team: text, who wrote it last, when.
    memories: HashMap<String, (String, String, Timestamp)>,
    goals: Vec<cm_store::TeamGoalRecord>,
    integrations: Vec<cm_store::TeamIntegrationRecord>,
    jobs: Vec<cm_store::TeamJobRecord>,
    merges: Vec<cm_store::TeamMergeItemRecord>,
    held: Vec<cm_store::TeamWorkerRecord>,
    paused: Option<Timestamp>,
}

/// Converts the old teams when that was not done yet; `data` is the daemon's data folder.
pub(crate) async fn run(
    store: &StoreHandle,
    data: &Path,
    language: Language,
) -> Result<(), ApiError> {
    let old = store
        .call(|store| {
            if store.is_crew_converted()? {
                return Ok(None);
            }
            let teams = store.list_teams()?;
            let mut memories = HashMap::new();
            for team in &teams {
                let memory = store.team_memory(&team.id)?;
                if let Some(at) = memory.updated_at.filter(|_| !memory.text.is_empty()) {
                    let by = memory.updated_by.unwrap_or_else(|| "user".to_owned());
                    memories.insert(team.id.clone(), (memory.text, by, at));
                }
            }
            Ok(Some(Old {
                teams,
                memories,
                goals: store.all_team_goals()?,
                integrations: store.all_team_integrations()?,
                jobs: store.list_team_jobs()?,
                merges: store.all_team_merge_items()?,
                held: store.team_worker_holds()?,
                paused: store.team_pause()?.map(|pause| pause.since),
            }))
        })
        .await?;
    let Some(old) = old else {
        return Ok(());
    };
    let now = Timestamp::now();
    let (mut conversion, pictures) = plan::plan(&old, language, now)?;
    fit::fit(&mut conversion).log();
    let counts = (conversion.projects.len(), conversion.tasks.len());
    let was_first = store
        .call(move |store| store.convert_to_crew(&conversion, now))
        .await?;
    if !was_first {
        return Ok(());
    }
    copy_pictures(data.join("teams"), pictures).await;
    tracing::info!(
        projects = counts.0,
        tasks = counts.1,
        "converted the old teams into the crew"
    );
    Ok(())
}

/// A role's picture, for each card it became.
struct Picture {
    project: String,
    role: String,
    member: String,
}

async fn copy_pictures(root: PathBuf, pictures: Vec<Picture>) {
    if pictures.is_empty() {
        return;
    }
    let copied = tokio::task::spawn_blocking(move || {
        for one in pictures {
            let copied = picture::read(&root, &one.project, &one.role).and_then(|png| {
                let Some(png) = png else { return Ok(()) };
                let staged = picture::stage(&root, &one.project, &png)?;
                picture::publish(staged, &root, &one.project, &one.member)
            });
            if copied.is_err() {
                tracing::warn!(project = one.project, "could not copy a role's picture");
            }
        }
    })
    .await;
    if copied.is_err() {
        tracing::warn!("could not copy the roles' pictures");
    }
}

fn has_picture(avatar: &str) -> bool {
    matches!(
        from_json::<TeamRoleAvatar>(avatar),
        Some(TeamRoleAvatar::Image { .. })
    )
}

impl Crew {
    /// The report a task of before the rewrite left beside its transcript.
    pub(super) async fn old_report(&self, task: &Task) -> Option<String> {
        let folder = self.task_folder(&task.project)?;
        let id = task.id.clone();
        let report = tokio::task::spawn_blocking(move || crate::team::report::load(&folder, &id))
            .await
            .ok()
            .flatten()?;
        Some(
            report
                .chars()
                .take(cm_proto::MAX_CREW_REPORT_CHARS)
                .collect(),
        )
    }
}

#[cfg(test)]
mod tests;
