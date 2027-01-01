//! What puts workers on a project's cards in the App's window, or gives it folders. It says there,
//! before the press, what an account's Antigravity starts by itself in the project's folders: the press is the
//! person's word that it may (`super::consent`). A phone says nothing of it and has its changes
//! made as they are.

use std::sync::Arc;

use cm_proto::{
    AddCrewMember, ApiError, ApplyCrewLineup, CrewLineup, CrewProject, NewCrewProject,
    UpdateCrewMember, UpdateCrewProject,
};

use super::asker::only_the_person;
use super::{Crew, person};

pub(super) async fn create_project(
    crew: &Arc<Crew>,
    params: NewCrewProject,
) -> Result<CrewProject, ApiError> {
    let project = crew.create_project(params).await?;
    let leads: Vec<_> = project.members.iter().map(|lead| &lead.worker).collect();
    // It has no goal yet that would have started before.
    crew.as_let(&project.id, leads, async { Ok(()) }).await?;
    Ok(project)
}

/// Its settings say it by what adds a folder, and which one was picked while they did: the list
/// they send may hold others that came by a phone, or were taken out and put back.
pub(super) async fn update_project(
    crew: &Arc<Crew>,
    mut params: UpdateCrewProject,
) -> Result<CrewProject, ApiError> {
    let told_of = std::mem::take(&mut params.told_of);
    let before = crew.folders_of(&params.project);
    let project = crew.update_project(params).await?;
    if !told_of.is_empty() {
        crew.let_into_new(&project, &before, told_of).await;
    }
    Ok(project)
}

pub(super) async fn add_member(
    crew: &Arc<Crew>,
    params: AddCrewMember,
) -> Result<CrewProject, ApiError> {
    let (project, worker) = (params.project.clone(), params.member.worker.clone());
    crew.as_let(&project, [&worker], crew.add_member(params))
        .await
}

/// A card that keeps its worker says nothing new of it.
pub(super) async fn update_member(
    crew: &Arc<Crew>,
    params: UpdateCrewMember,
) -> Result<CrewProject, ApiError> {
    let project = params.project.clone();
    let worker = crew
        .new_on_card(&project, &params.id, &params.member)
        .cloned();
    crew.as_let(&project, &worker, crew.update_member(params))
        .await
}

pub(super) async fn apply_lineup(
    crew: &Arc<Crew>,
    params: ApplyCrewLineup,
) -> Result<CrewLineup, ApiError> {
    only_the_person("decides a lineup")?;
    let (project, workers) = crew
        .lineup_workers(&params.lineup, params.members.as_deref())
        .await?;
    crew.as_let(&project, &workers, person::apply_lineup(crew, params))
        .await
}
