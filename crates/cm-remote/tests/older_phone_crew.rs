//! What a phone already out there reads of 協作 from a computer of the second phone version: its
//! types as they were in the version it was built with (717aea08f, which the first list version
//! of the app, f734aca, pins), read from what this version writes. Only the fields a test looks
//! at are copied, with the attributes they had: an older phone ignored any other field, as it
//! ignores the new ones. They are copied here as they were and stay so.
#![allow(clippy::unwrap_used, dead_code)]

mod api_support;

use api_support::crew::{
    goal_json, goal2_json, merged, project_json, project2_json, task_old_json, task2_json,
    worker_json, worker2_json,
};
use cm_remote::api::{
    CrewChange, CrewGoal, CrewHandoverCause, CrewHistoryKind, CrewMergeResult, CrewProblem,
    CrewProject, CrewTask, CrewWaitReason, CrewWorker, ForOlderPhone,
};
use pretty_assertions::assert_eq;
use serde::de::DeserializeOwned;
use serde::{Deserialize, Deserializer, Serialize};
use serde_json::{Value, json};

fn or_unknown<'de, D, T>(deserializer: D) -> Result<T, D::Error>
where
    D: Deserializer<'de>,
    T: DeserializeOwned + Default,
{
    let value = Value::deserialize(deserializer)?;
    Ok(serde_json::from_value(value).unwrap_or_default())
}

macro_rules! old_words {
    ($($name:ident { $($variant:ident,)* })*) => {$(
        #[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Deserialize)]
        #[serde(rename_all = "snake_case")]
        enum $name {
            $($variant,)*
            #[default]
            #[serde(other)]
            Unknown,
        }
    )*};
}

old_words! {
    OldWaitReason { Dependency, Seat, Resting, Memory, Capacity, Paused, Folder, }
    OldTaskState { Waiting, Working, Asking, Stopped, Done, Closed, }
    OldStopReason { Quiet, Exited, Error, Refused, CannotStart, ByLead, ByYou, Update, }
    OldQuestionTo { Lead, You, }
    OldMergeResult { Merged, Nothing, Conflict, Refused, }
    OldHistoryKind {
        Created, Started, Resumed, Asked, Answered, Messaged, Note, Rested, Retried, Nudged,
        Stopped, Reported, Moved, Merged, MergeConflict, Closed, Kept,
    }
    OldGoalWaitReason {
        NoLead, SeatsFull, Resting, SignedOut, NeedsAuthorization, Held, FolderNotShared,
        ClaudeNotReady, Unavailable, Paused, Memory,
    }
    OldHandoverCause {
        WeeklyLimit, FiveHourLimit, Failures, SignInEnded, MemberHeld, MemberRemoved, Unavailable,
        Rerouted, Escalated,
    }
    OldProblem { SignedOut, ProgramMissing, VersionNotAllowed, NeedsAuthorization, CannotStart, }
    OldWorkerState { Ready, Working, Resting, Unavailable, }
}

#[derive(Debug, PartialEq, Deserialize)]
#[serde(rename_all = "camelCase")]
struct OldTask {
    id: String,
    #[serde(default, deserialize_with = "or_unknown")]
    state: OldTaskState,
    #[serde(default)]
    wait: Option<OldWait>,
    #[serde(default)]
    question: Option<OldQuestion>,
    #[serde(default)]
    stop: Option<OldStop>,
    #[serde(default)]
    closed: Option<OldClosed>,
    #[serde(default)]
    summary: Option<String>,
    #[serde(default)]
    is_live: bool,
}

#[derive(Debug, PartialEq, Default, Deserialize)]
#[serde(rename_all = "camelCase")]
struct OldWait {
    #[serde(default, deserialize_with = "or_unknown")]
    reason: OldWaitReason,
    #[serde(default)]
    tasks: Vec<String>,
    #[serde(default)]
    until: Option<String>,
}

#[derive(Debug, PartialEq, Deserialize)]
#[serde(rename_all = "camelCase")]
struct OldQuestion {
    id: String,
    #[serde(default)]
    options: Vec<String>,
    #[serde(default, deserialize_with = "or_unknown")]
    to: OldQuestionTo,
}

#[derive(Debug, PartialEq, Default, Deserialize)]
#[serde(rename_all = "camelCase")]
struct OldStop {
    #[serde(default, deserialize_with = "or_unknown")]
    reason: OldStopReason,
    #[serde(default)]
    detail: Option<String>,
}

#[derive(Debug, PartialEq, Deserialize)]
#[serde(rename_all = "camelCase")]
struct OldClosed {
    #[serde(default)]
    how: String,
    #[serde(default)]
    commit: Option<String>,
    #[serde(default)]
    by: String,
    at: String,
}

#[derive(Debug, PartialEq, Deserialize)]
#[serde(rename_all = "camelCase")]
struct OldMerge {
    task: OldTask,
    #[serde(default, deserialize_with = "or_unknown")]
    result: OldMergeResult,
}

#[derive(Debug, PartialEq, Deserialize)]
#[serde(rename_all = "camelCase")]
struct OldGoal {
    id: String,
    #[serde(default)]
    waiting: Option<OldGoalWaiting>,
    #[serde(default)]
    delay: Option<OldDelay>,
    #[serde(default)]
    lead_changes: Vec<OldLeadChange>,
    #[serde(default)]
    is_archived: bool,
}

#[derive(Debug, PartialEq, Deserialize)]
#[serde(rename_all = "camelCase")]
struct OldGoalWaiting {
    #[serde(default, deserialize_with = "or_unknown")]
    reason: OldGoalWaitReason,
}

#[derive(Debug, PartialEq, Deserialize)]
#[serde(rename_all = "camelCase")]
struct OldDelay {
    #[serde(default)]
    cause: Option<OldHandoverCause>,
}

#[derive(Debug, PartialEq, Deserialize)]
#[serde(rename_all = "camelCase")]
struct OldLeadChange {
    #[serde(default)]
    cause: Option<OldHandoverCause>,
    #[serde(default)]
    context_lost: bool,
}

#[derive(Debug, PartialEq, Deserialize)]
#[serde(rename_all = "camelCase")]
struct OldProject {
    id: String,
    #[serde(default)]
    members: Vec<OldMember>,
    #[serde(default)]
    ask_before_landing: bool,
}

#[derive(Debug, PartialEq, Deserialize)]
#[serde(rename_all = "camelCase")]
struct OldMember {
    id: String,
    #[serde(default)]
    name: String,
    #[serde(default)]
    seats: u32,
}

#[derive(Debug, PartialEq, Deserialize)]
#[serde(rename_all = "camelCase")]
struct OldWorker {
    #[serde(default, deserialize_with = "or_unknown")]
    state: OldWorkerState,
    #[serde(default)]
    problem: Option<OldProblem>,
    #[serde(default)]
    running: Vec<String>,
    #[serde(default)]
    desktop: Option<OldStanding>,
}

#[derive(Debug, PartialEq, Deserialize)]
#[serde(rename_all = "camelCase")]
struct OldStanding {
    #[serde(default, deserialize_with = "or_unknown")]
    state: OldWorkerState,
    #[serde(default)]
    problem: Option<OldProblem>,
}

#[derive(Debug, PartialEq, Default, Deserialize)]
#[serde(
    tag = "kind",
    rename_all = "camelCase",
    rename_all_fields = "camelCase"
)]
enum OldChange {
    ProjectRemoved {
        project: String,
    },
    GoalRemoved {
        goal: String,
    },
    Reload,
    #[default]
    #[serde(other)]
    Unknown,
}

fn old<T: DeserializeOwned>(written: &impl Serialize) -> T {
    serde_json::from_value(serde_json::to_value(written).unwrap()).unwrap()
}

/// What this version writes of `json`, as an older phone reads it.
fn read_new<N: Serialize + DeserializeOwned, O: DeserializeOwned>(json: Value) -> O {
    let new: N = serde_json::from_value(json).unwrap();
    old(&new)
}

/// The same, once folded for it.
fn read_folded<N: Serialize + DeserializeOwned + ForOlderPhone, O: DeserializeOwned>(
    json: Value,
) -> O {
    let mut new: N = serde_json::from_value(json).unwrap();
    new.for_older_phone();
    old(&new)
}

#[test]
fn an_older_phone_reads_what_crew2_adds_and_sees_none_of_it() {
    let task: OldTask = read_new::<CrewTask, _>(task2_json());
    assert_eq!(task, read_new::<CrewTask, OldTask>(task_old_json()));
    assert_eq!(task.wait.as_ref().unwrap().reason, OldWaitReason::Resting);
    let goal: OldGoal = read_new::<CrewGoal, _>(goal2_json());
    assert_eq!(goal.lead_changes[0].cause, None);
    assert!(goal.lead_changes[0].context_lost);
    let project: OldProject = read_new::<CrewProject, _>(project2_json());
    assert_eq!(project, read_new::<CrewProject, OldProject>(project_json()));
    let worker: OldWorker = read_new::<CrewWorker, _>(worker2_json());
    assert_eq!(worker, read_new::<CrewWorker, OldWorker>(worker_json()));
}

#[test]
fn folded_it_reads_as_it_did_before() {
    assert_eq!(
        read_folded::<CrewTask, OldTask>(task2_json()),
        read_new::<CrewTask, OldTask>(task_old_json())
    );
    assert_eq!(
        read_folded::<CrewGoal, OldGoal>(goal2_json()),
        read_new::<CrewGoal, OldGoal>(goal_json())
    );
    let merge: OldMerge = old(&json!({ "task": task2_json(), "result": "handed_in" }));
    assert_eq!(merge.result, OldMergeResult::Unknown);
    let mut lead = goal2_json();
    lead["leadChanges"][0]["cause"] = json!("unavailable");
    let mut new: CrewGoal = serde_json::from_value(lead).unwrap();
    new.for_older_phone();
    let read: OldGoal = old(&new);
    assert_eq!(
        read.lead_changes[0].cause,
        Some(OldHandoverCause::Unavailable)
    );
}

/// Each new word becomes the one the computer gave an older phone before it had it: never one
/// an older phone cannot read, but where it was `unknown` already.
#[test]
fn each_new_word_folds_to_one_an_older_phone_knows() {
    fn read<O: DeserializeOwned>(word: impl Serialize) -> O {
        old(&word)
    }
    for (new, before) in [
        (CrewWaitReason::Quota, OldWaitReason::Resting),
        (CrewWaitReason::Chats, OldWaitReason::Seat),
        (CrewWaitReason::Condition, OldWaitReason::Unknown),
        (CrewWaitReason::HandIn, OldWaitReason::Dependency),
    ] {
        assert_eq!(
            read::<OldWaitReason>(new.for_older_phone()),
            before,
            "{new:?}"
        );
    }
    for word in CrewHistoryKind::ALL {
        let folded: OldHistoryKind = read(word.for_older_phone());
        assert_ne!(folded, OldHistoryKind::Unknown, "{word:?}");
    }
    for word in CrewProblem::ALL {
        let folded: OldProblem = read(word.for_older_phone());
        assert_ne!(folded, OldProblem::Unknown, "{word:?}");
    }
    let chats: OldGoalWaitReason =
        read(cm_remote::api::CrewGoalWaitReason::Chats.for_older_phone());
    assert_eq!(chats, OldGoalWaitReason::SeatsFull);
    let record: OldHandoverCause = read(CrewHandoverCause::RecordTooLarge.for_older_phone());
    assert_eq!(record, OldHandoverCause::Unavailable);
    // As 0.1.58 answers it, with `isHandedIn` and words that say the queue took it.
    let merged_word: OldMergeResult = read(CrewMergeResult::HandedIn.for_older_phone());
    assert_eq!(merged_word, OldMergeResult::Merged);
}

#[test]
fn the_new_events_read_as_unknown_should_one_reach_an_older_phone() {
    for kind in ["inbox", "watch", "job"] {
        let change: CrewChange =
            serde_json::from_value(json!({ "kind": kind, "project": "g1a2b3" })).unwrap();
        assert_eq!(old::<OldChange>(&change), OldChange::Unknown);
    }
    let removed: CrewChange =
        serde_json::from_value(json!({ "kind": "goalRemoved", "goal": "o1a2b3" })).unwrap();
    assert_eq!(
        old::<OldChange>(&removed),
        OldChange::GoalRemoved {
            goal: "o1a2b3".into()
        }
    );
    let detail = merged(task_old_json(), json!({ "summary": "做了一半" }));
    let task: OldTask = read_folded::<CrewTask, _>(detail);
    assert_eq!(task.summary.as_deref(), Some("做了一半"));
}
