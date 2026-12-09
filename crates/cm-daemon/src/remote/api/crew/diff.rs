//! What a task changed, as a phone reads it (`crew.taskDiff`): the files by id, then one file's
//! hunks a page at a time (`diff_page`), each line as a tool's output reads.

use cm_proto as local;
use cm_remote::api::limits::{MAX_CREW_DIFF_FILES, MAX_CREW_DIFF_LINES};
use cm_remote::api::{ApiError, CrewTaskDiff, Missing};

use super::diff_page;
use super::errors::to_phone;
use super::fit;
use crate::remote::crew::view::{View, diff_file_id};

/// Without a file, the files; with one, also its hunks from `after` on, by the lines they hold.
pub(super) async fn read(
    view: &View,
    query: cm_remote::api::CrewTaskDiffQuery,
) -> Result<CrewTaskDiff, ApiError> {
    let listed = view
        .crew
        .task_diff(&local::CrewTaskDiffQuery {
            task: query.task.clone(),
            path: None,
        })
        .await
        .map_err(|error| to_phone(&error))?;
    let mut answer = CrewTaskDiff {
        task: query.task.clone(),
        is_cut: listed.is_cut || listed.files.len() > MAX_CREW_DIFF_FILES,
        base: listed.base.clone(),
        head: listed.head.clone(),
        ..CrewTaskDiff::default()
    };
    if query.after.is_none() {
        answer.files = listed
            .files
            .iter()
            .take(MAX_CREW_DIFF_FILES)
            .map(|file| view.diff_file(&query.task, file))
            .collect();
    }
    let Some(file) = query.file else {
        while !fit::fits_page(&answer) && answer.files.len() > 1 {
            let kept = answer.files.len() * 3 / 4;
            answer.files.truncate(kept);
            answer.is_cut = true;
        }
        return Ok(answer);
    };
    let path = listed
        .files
        .iter()
        .map(|found| found.path.as_str())
        .find(|path| diff_file_id(&query.task, path) == file)
        .ok_or(ApiError::NotFound {
            what: Missing::File,
        })?
        .to_owned();
    let task = view
        .crew
        .task_view(&query.task)
        .await
        .map_err(|error| to_phone(&error))?;
    let read = view
        .crew
        .task_diff(&local::CrewTaskDiffQuery {
            task: query.task.clone(),
            path: Some(path),
        })
        .await
        .map_err(|error| to_phone(&error))?;
    answer.file = Some(file);
    answer.is_binary = read.is_binary;
    answer.is_cut |= read.is_cut;
    let mut lines = 0;
    let mut hunks = Vec::new();
    for hunk in &read.hunks {
        lines += hunk.lines.len();
        if lines > MAX_CREW_DIFF_LINES {
            answer.is_cut = true;
            break;
        }
        hunks.push(view.diff_hunk(&task, hunk));
    }
    diff_page::page(&answer, &hunks, query.after.as_deref())
}
