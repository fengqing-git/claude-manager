//! What a phone reads of 協作, each answer cut to what one holds.

use std::sync::Arc;

use cm_proto::{CrewMemberTarget, CrewTasksQuery, TeamRoleImage, TeamTranscriptQuery};
use cm_remote::api::limits::{
    CREW_GOALS_PAGE, CREW_TASKS_PAGE, CREW_TRANSCRIPT_PAGE, MAX_CREW_LINEUPS, MAX_FOLDERS,
    MAX_OVERVIEW_GOALS, page_limit,
};
use cm_remote::api::{
    AccountAvatar, ApiError, ApiRequest, ApiResponse, AvatarPicture, CrewFolders, CrewGoalPage,
    CrewGoalsQuery, CrewLineups, CrewOverview, CrewTaskPage, CrewTaskTextQuery, CrewTextOf,
    CrewTranscriptQuery, Missing, limits,
};

use super::errors::to_phone;
use super::fit;
use crate::remote::crew::Crews;
use crate::remote::crew::view::{View, pause, worker_from};

/// Tasks that wait for the person an overview lists; a computer with more lists the longest
/// waiting.
const MAX_NEEDING: usize = 200;

/// The answer to a request that changes nothing; `None` for one that does.
pub(super) async fn answer(
    crews: &Arc<dyn Crews>,
    request: ApiRequest,
    crew2: bool,
) -> Option<Result<ApiResponse, ApiError>> {
    Some(match request {
        ApiRequest::CrewGoals(query) => goals(crews, crew2, &query).map(ApiResponse::CrewGoals),
        ApiRequest::CrewGoal(get) => view(crews, crew2).and_then(|view| {
            let goal = view
                .crew
                .goal_view(&get.goal)
                .map_err(|error| to_phone(&error))?;
            Ok(ApiResponse::CrewGoal(view.goal(&goal)))
        }),
        ApiRequest::CrewTasks(query) => {
            tasks(crews, crew2, query).await.map(ApiResponse::CrewTasks)
        }
        ApiRequest::CrewTaskDetail(get) => detail(crews, crew2, &get.task).await,
        ApiRequest::CrewTaskText(query) => text(crews, crew2, &query).await,
        ApiRequest::CrewTranscript(query) => transcript(crews, crew2, query).await,
        ApiRequest::CrewHandbook(get) => view(crews, crew2).and_then(|view| {
            let handbook = view
                .crew
                .handbook(&get.project)
                .map_err(|error| to_phone(&error))?;
            Ok(ApiResponse::CrewHandbook(view.handbook(handbook)))
        }),
        ApiRequest::CrewMemberImage(query) => {
            let target = CrewMemberTarget {
                project: query.project,
                member: query.member,
            };
            picture(crews, crew2, target, query.version).await
        }
        ApiRequest::CrewHostUsage(_) => crews
            .host_usage()
            .await
            .map(|usage| ApiResponse::CrewHostUsage(crate::remote::crew::view::host_usage(&usage)))
            .map_err(|error| to_phone(&error)),
        ApiRequest::CrewLineups(query) => lineups(crews, crew2, &query.project).await,
        ApiRequest::CrewFolders(_) => folders(crews, crew2).await,
        ApiRequest::CrewChoices(query) => choices(crews, crew2, &query.worker).await,
        request => return super::look::answer(crews, request, crew2).await,
    })
}

fn view(crews: &Arc<dyn Crews>, crew2: bool) -> Result<View, ApiError> {
    crews
        .view()
        .map(|view| view.for_phone(crew2))
        .map_err(|error| to_phone(&error))
}

/// All of 協作 as it is now.
pub(super) async fn overview(
    crews: &Arc<dyn Crews>,
    crew2: bool,
) -> Result<CrewOverview, ApiError> {
    let view = view(crews, crew2)?;
    let crew = &view.crew;
    let projects = crew.projects();
    let workers = crew.workers().await.map_err(|error| to_phone(&error))?;
    let lineups = crew
        .pending_lineups()
        .await
        .map_err(|error| to_phone(&error))?;
    let mut goals = Vec::new();
    for project in &projects {
        // One deleted meanwhile has none.
        let listed = crew.goals(&project.id).unwrap_or_default();
        goals.extend(
            listed
                .iter()
                .filter(|goal| !goal.is_archived)
                .take(MAX_OVERVIEW_GOALS)
                .map(|goal| view.goal(goal)),
        );
    }
    Ok(CrewOverview {
        pause: pause(crew.pause_state()),
        projects: projects
            .iter()
            .map(|project| view.project(project))
            .collect(),
        workers: workers.iter().map(|worker| view.worker(worker)).collect(),
        goals,
        tasks: crew
            .needing_person()
            .iter()
            .take(MAX_NEEDING)
            .map(|task| view.task(task))
            .collect(),
        lineups: lineups.iter().map(|lineup| view.lineup(lineup)).collect(),
        next: None,
    })
}

/// A goal is its own place in the list: the next page begins after it.
fn goals(
    crews: &Arc<dyn Crews>,
    crew2: bool,
    query: &CrewGoalsQuery,
) -> Result<CrewGoalPage, ApiError> {
    let view = view(crews, crew2)?;
    let mut listed = view
        .crew
        .goals(&query.project)
        .map_err(|error| to_phone(&error))?;
    let start = match &query.after {
        None => 0,
        Some(after) => {
            let at = listed.iter().position(|goal| goal.id == *after);
            at.ok_or_else(|| ApiError::Invalid {
                field: "after".to_owned(),
            })? + 1
        }
    };
    listed.drain(..start);
    if let Some(is_archived) = query.is_archived {
        listed.retain(|goal| goal.is_archived == is_archived);
    }
    let limit = usize::try_from(page_limit(query.limit, CREW_GOALS_PAGE)).unwrap_or(1);
    let has_more = listed.len() > limit;
    let mut page = CrewGoalPage {
        goals: listed
            .iter()
            .take(limit)
            .map(|goal| view.goal(goal))
            .collect(),
        next: None,
    };
    let mut is_cut = has_more;
    while page.goals.len() > 1 && !fit::fits_page(&page) {
        page.goals.pop();
        is_cut = true;
    }
    if is_cut {
        page.next = page.goals.last().map(|goal| goal.id.clone());
    }
    Ok(page)
}

/// Fewer tasks when the page would not fit, its `next` then the crew's own for what it left.
async fn tasks(
    crews: &Arc<dyn Crews>,
    crew2: bool,
    query: cm_remote::api::CrewTasksQuery,
) -> Result<CrewTaskPage, ApiError> {
    let view = view(crews, crew2)?;
    let mut limit = page_limit(query.limit, CREW_TASKS_PAGE);
    loop {
        let asked = CrewTasksQuery {
            project: query.project.clone(),
            goal: query.goal.clone(),
            member: query.member.clone(),
            text: query.text.clone(),
            closed: query.closed,
            result: None,
            after: query.after.clone(),
            limit: Some(limit),
        };
        let found = view
            .crew
            .tasks(asked)
            .await
            .map_err(|error| to_phone(&error))?;
        let page = CrewTaskPage {
            tasks: found.tasks.iter().map(|task| view.task(task)).collect(),
            next: found.next,
            total: found.total,
        };
        if limit <= 1 || fit::fits_page(&page) {
            return Ok(page);
        }
        limit /= 2;
    }
}

async fn detail(crews: &Arc<dyn Crews>, crew2: bool, task: &str) -> Result<ApiResponse, ApiError> {
    let view = view(crews, crew2)?;
    let detail = view
        .crew
        .task_detail(task)
        .await
        .map_err(|error| to_phone(&error))?;
    Ok(ApiResponse::CrewTaskDetail(fit::detail(
        view.detail(&detail),
    )))
}

async fn text(
    crews: &Arc<dyn Crews>,
    crew2: bool,
    query: &CrewTaskTextQuery,
) -> Result<ApiResponse, ApiError> {
    let view = view(crews, crew2)?;
    let (task, spec, report) = view
        .crew
        .task_texts(&query.task)
        .await
        .map_err(|error| to_phone(&error))?;
    let places = view.places_of(&task);
    let text = match query.of {
        CrewTextOf::Spec => Some(spec),
        CrewTextOf::Report => report.map(crate::crew::report_for_person),
        CrewTextOf::Question => task.question.map(|question| question.text),
        CrewTextOf::Unknown => None,
    };
    let text = text.ok_or(ApiError::NotFound {
        what: Missing::Text,
    })?;
    // Cut from the same words the detail's start was, so that offsets agree.
    limits::item_text_page(&places.words(&text), query.offset).map(ApiResponse::CrewTaskText)
}

async fn transcript(
    crews: &Arc<dyn Crews>,
    crew2: bool,
    query: CrewTranscriptQuery,
) -> Result<ApiResponse, ApiError> {
    let view = view(crews, crew2)?;
    let task = view
        .crew
        .task_view(&query.task)
        .await
        .map_err(|error| to_phone(&error))?;
    let places = view.places_of(&task);
    let page = view
        .crew
        .transcript(TeamTranscriptQuery {
            job: query.task,
            after: query.after,
            before: query.before,
            limit: Some(page_limit(query.limit, CREW_TRANSCRIPT_PAGE)),
        })
        .await
        .map_err(|error| to_phone(&error))?;
    let page = view.transcript(&page, &places);
    Ok(ApiResponse::CrewTranscript(fit::transcript(
        page,
        query.after.is_some(),
    )))
}

async fn lineups(
    crews: &Arc<dyn Crews>,
    crew2: bool,
    project: &str,
) -> Result<ApiResponse, ApiError> {
    let view = view(crews, crew2)?;
    let listed = view
        .crew
        .lineups(project)
        .await
        .map_err(|error| to_phone(&error))?;
    let mut shown: Vec<_> = listed.iter().map(|lineup| view.lineup(lineup)).collect();
    // What waits for the person comes first, whatever else does not fit.
    shown.sort_by_key(|lineup| lineup.state != cm_remote::api::CrewLineupState::Pending);
    shown.truncate(MAX_CREW_LINEUPS);
    Ok(ApiResponse::CrewLineups(fit::lineups(CrewLineups {
        lineups: shown,
    })))
}

async fn folders(crews: &Arc<dyn Crews>, crew2: bool) -> Result<ApiResponse, ApiError> {
    let view = view(crews, crew2)?;
    let shared = crews
        .shared_folders()
        .await
        .map_err(|error| to_phone(&error))?;
    Ok(ApiResponse::CrewFolders(CrewFolders {
        folders: shared
            .iter()
            .take(MAX_FOLDERS)
            .map(|folder| view.folder(&folder.path))
            .collect(),
    }))
}

async fn choices(
    crews: &Arc<dyn Crews>,
    crew2: bool,
    worker: &cm_remote::api::CrewWorkerRef,
) -> Result<ApiResponse, ApiError> {
    // Read first, so that a crew that could not be read says so.
    view(crews, crew2)?;
    let worker = worker_from(worker).ok_or(ApiError::NotFound {
        what: Missing::Worker,
    })?;
    crews
        .choices(&worker)
        .await
        .map(ApiResponse::CrewChoices)
        .map_err(|error| to_phone(&error))
}

/// A member's picture made small, unless the phone has its version.
async fn picture(
    crews: &Arc<dyn Crews>,
    crew2: bool,
    target: CrewMemberTarget,
    version: Option<String>,
) -> Result<ApiResponse, ApiError> {
    use base64::Engine as _;
    use base64::engine::general_purpose::STANDARD;
    let view = view(crews, crew2)?;
    let found = view
        .crew
        .member_image(target)
        .await
        .map_err(|error| to_phone(&error))?;
    let avatar = match found {
        None => AccountAvatar::none(),
        Some(TeamRoleImage { version: now, .. }) if version.as_deref() == Some(now.as_str()) => {
            AccountAvatar::unchanged(now)
        }
        Some(TeamRoleImage {
            version: now,
            data_url,
        }) => {
            let png = data_url
                .split_once(',')
                .and_then(|(_, data)| STANDARD.decode(data).ok())
                .ok_or(ApiError::Internal)?;
            let small = crate::avatar::phone::small(png)
                .await
                .map_err(|error| to_phone(&error))?;
            AccountAvatar {
                version: Some(now),
                picture: Some(AvatarPicture {
                    media_type: small.media_type,
                    size: small.size,
                    data: STANDARD.encode(&small.bytes),
                }),
            }
        }
    };
    Ok(ApiResponse::CrewMemberImage(avatar))
}
