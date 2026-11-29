//! 監工's `checks` (read-only, `docs/team-dispatch.md`〈任務驗收從允許清單挑〉〈誰能設、限制〉):
//! every project's list of checks, as the person set them in Claude Manager, its goal's
//! acceptance matrix with the latest result of each cell, and the platforms a matrix may name.
//! 監工 names checks by id in a task's `checks` and in `set_matrix`; it never writes or changes
//! one.

use std::sync::Arc;

use cm_proto::{TeamCheckDef, TeamCheckWhen};
use serde_json::{Value, json};

use crate::team::Team;
use crate::team::delegate::Caller;
use crate::team::tools::args::{NoArguments, parse};
use crate::teams::convert::word;

/// What the answer says about the lists.
const NOTE: &str = "Name checks by id in a task's checks, and per platform in set_matrix; \
    only the user adds checks or changes their commands, in Claude Manager. A task that names \
    none runs the checks marked task after each report; merge checks run on the goal's \
    integration branch after each merge, and final checks once every task of the goal is \
    merged. matrix is this goal's acceptance matrix: each cell runs at the final checks on its \
    platform, besides the final checks; setBy user marks a cell only the user removes; \
    isCurrent says a result is of the branch as it is now. \
    platforms are those a matrix may name: this computer can run checks there and a member can \
    build and test there.";

pub(super) async fn checks(
    team: &Arc<Team>,
    caller: &Caller,
    arguments: Value,
) -> Result<Value, String> {
    let NoArguments {} = parse(arguments)?;
    caller.admitted(team).await?;
    let id = caller.team().unwrap_or_default().to_owned();
    let lists = {
        let id = id.clone();
        team.store
            .call(move |store| store.team_check_def_lists(&id))
            .await
            .map_err(|_| "Claude Manager could not read the projects' checks".to_owned())?
    };
    let projects: Vec<Value> = lists
        .into_iter()
        .map(|(folder, records)| {
            let checks: Vec<Value> = records
                .into_iter()
                .filter_map(crate::teams::checks::check_def_view)
                .map(|check| shown(&check))
                .collect();
            json!({"folder": folder, "checks": checks})
        })
        .collect();
    let mut answer = json!({"projects": projects, "note": NOTE});
    if let Some(lead) = &caller.lead {
        answer["matrix"] = matrix_of(team, &lead.goal).await;
    }
    answer["platforms"] = json!(platforms(team, &id).await);
    Ok(answer)
}

/// The goal's matrix as 監工 reads it: its cells, and each result with whether it is of the
/// integration branch's head.
async fn matrix_of(team: &Team, goal: &str) -> Value {
    let id = goal.to_owned();
    let kept = team
        .store
        .call(move |store| store.team_goal_matrix(&id))
        .await
        .ok()
        .flatten()
        .map(crate::teams::matrix::matrix_view);
    let Some(matrix) = kept else {
        return json!({"cells": [], "results": []});
    };
    let head = match team.goal_record(goal).await {
        Some(record) => {
            let repository = team.goal_repository(&record).await;
            let id = goal.to_owned();
            team.store
                .call(move |store| store.team_integration(&id, &repository))
                .await
                .ok()
                .flatten()
                .and_then(|integration| integration.head)
        }
        None => None,
    };
    let id = goal.to_owned();
    let setters = team
        .store
        .call(move |store| store.team_goal_matrix_setters(&id))
        .await
        .unwrap_or_default();
    let cells: Vec<Value> = matrix
        .cells
        .iter()
        .map(|cell| {
            let set_by = setters
                .iter()
                .find(|(kept, _)| kept.platform == word(&cell.platform) && kept.check == cell.check)
                .map(|(_, set_by)| set_by.as_str());
            let mut shown = json!({"platform": word(&cell.platform), "check": cell.check});
            if let Some(set_by) = set_by {
                shown["setBy"] = json!(set_by);
            }
            shown
        })
        .collect();
    let results: Vec<Value> = matrix
        .results
        .iter()
        .map(|result| {
            json!({
                "platform": word(&result.platform),
                "check": result.check,
                "outcome": word(&result.outcome),
                "commit": result.commit,
                "isCurrent": head.as_deref() == Some(result.commit.as_str()),
            })
        })
        .collect();
    let mut shown = json!({"cells": cells, "results": results});
    if let Some(by) = &matrix.set_by {
        shown["setBy"] = json!(word(by));
    }
    shown
}

/// The platforms a matrix of the team may name: this computer runs checks there, and a member
/// of the team but 監工 builds and tests there.
async fn platforms(team: &Team, id: &str) -> Vec<String> {
    let Some(found) = team.role_team(id).await else {
        return Vec::new();
    };
    let profiles = crate::teams::profiles::read(&team.store)
        .await
        .unwrap_or_default();
    let served = crate::teams::matrix::served_platforms(&found, &profiles);
    crate::teams::matrix::runnable_platforms()
        .iter()
        .filter(|platform| served.contains(platform))
        .map(word)
        .collect()
}

/// One check as 監工 reads it: its command shown, never to be written.
fn shown(check: &TeamCheckDef) -> Value {
    let when: Vec<&str> = check
        .when
        .iter()
        .map(|when| match when {
            TeamCheckWhen::Task => "task",
            TeamCheckWhen::Merge => "merge",
            TeamCheckWhen::Final => "final",
        })
        .collect();
    let mut shown = json!({
        "id": check.id,
        "when": when,
        "timeoutMinutes": check.timeout_minutes,
        "command": check.command,
    });
    if let Some(name) = &check.name {
        shown["name"] = json!(name);
    }
    if let Some(platform) = &check.platform {
        shown["platform"] = json!(word(platform));
    }
    shown
}

#[cfg(test)]
mod tests {
    use cm_proto::WorkPlatform;

    use super::*;

    #[test]
    fn a_check_shows_its_command_and_where_it_runs() {
        let check = TeamCheckDef {
            id: "e2e-mac".into(),
            name: Some("End to end".into()),
            command: "just e2e".into(),
            timeout_minutes: 30,
            platform: Some(WorkPlatform::Mac),
            when: vec![TeamCheckWhen::Merge, TeamCheckWhen::Final],
        };
        assert_eq!(
            shown(&check),
            json!({"id": "e2e-mac", "name": "End to end", "when": ["merge", "final"],
                "timeoutMinutes": 30, "platform": "mac", "command": "just e2e"})
        );
        assert!(NOTE.contains("only the user adds checks"));
    }
}
