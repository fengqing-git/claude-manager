//! 協作 as the computer's second phone version adds it: each new answer reads whole and a newer
//! computer's still reads, each new request is written as a phone writes it, a phone that did not
//! ask for `crew2` gets what it got before byte for byte, and the largest new values fit.
#![allow(clippy::unwrap_used)]

mod api_support;

use api_support::crew::{
    self, CREW2_METHODS, GOAL, TASK, crew2_answer_json, crew2_body, goal_json, goal2_json, merged,
    project_json, project2_json, task_old_json, task2_json, worker_json, worker2_json,
};
use api_support::{AT, from_json};
use cm_remote::api::{
    AnswerCrewAsk, ApiError, ApiRequest, ApiResponse, ApproveCrewCommand, CancelCrewWatch,
    CleanCrewOldWorktrees, CrewAgent, CrewAgents, CrewAgentsQuery, CrewBatch, CrewBatchOutcome,
    CrewBatchResult, CrewChange, CrewCommandText, CrewCondition, CrewDigest, CrewDigestQuery,
    CrewGoal, CrewHandoverCause, CrewHistoryKind, CrewInbox, CrewInboxKind, CrewJob, CrewJobs,
    CrewJobsQuery, CrewMachines, CrewMachinesQuery, CrewMerge, CrewMergeResult, CrewOldWorktrees,
    CrewOldWorktreesQuery, CrewProblem, CrewProject, CrewRefusal, CrewReportStanding,
    CrewReviewComments, CrewReviewCommentsQuery, CrewTask, CrewTaskDetail, CrewTaskDiff,
    CrewTaskDiffQuery, CrewTaskNotes, CrewWaitReason, CrewWatch, CrewWatches, CrewWatchesQuery,
    CrewWorker, CrewWorktrees, CrewWorktreesQuery, DismissCrewAsk, ForOlderPhone, ForkCrewTask,
    GetCrewInbox, HandInCrewTask, Method, Missing, OpenCrewGoalAnew, RemoveCrewWorktree,
    SendBackCrewReview, SetCrewAgentChoice, StopCrewJob, limits, mark_hidden,
};
use pretty_assertions::assert_eq;
use serde::Serialize;
use serde::de::DeserializeOwned;
use serde_json::{Value, json};

fn again<T: Serialize + DeserializeOwned>(value: &Value) -> Value {
    let read: T = serde_json::from_value(value.clone()).unwrap();
    serde_json::to_value(read).unwrap()
}

/// What a phone writes, read as the type reads it and written back.
fn request_again(method: &str, body: &Value) -> Value {
    match method {
        "crew.inbox" => again::<GetCrewInbox>(body),
        "crew.answerAsk" => again::<AnswerCrewAsk>(body),
        "crew.dismissAsk" => again::<DismissCrewAsk>(body),
        "crew.reviewComments" => again::<CrewReviewCommentsQuery>(body),
        "crew.sendBack" => again::<SendBackCrewReview>(body),
        "crew.forkTask" => again::<ForkCrewTask>(body),
        "crew.batch" => again::<CrewBatch>(body),
        "crew.digest" => again::<CrewDigestQuery>(body),
        "crew.handIn" => again::<HandInCrewTask>(body),
        "crew.watches" => again::<CrewWatchesQuery>(body),
        "crew.cancelWatch" => again::<CancelCrewWatch>(body),
        "crew.jobs" => again::<CrewJobsQuery>(body),
        "crew.stopJob" => again::<StopCrewJob>(body),
        "crew.machines" => again::<CrewMachinesQuery>(body),
        "crew.openGoalAnew" => again::<OpenCrewGoalAnew>(body),
        "crew.taskDiff" => again::<CrewTaskDiffQuery>(body),
        "crew.approve" => again::<ApproveCrewCommand>(body),
        "crew.worktrees" => again::<CrewWorktreesQuery>(body),
        "crew.removeWorktree" => again::<RemoveCrewWorktree>(body),
        "crew.agents" => again::<CrewAgentsQuery>(body),
        "crew.setAgentChoice" => again::<SetCrewAgentChoice>(body),
        "crew.oldWorktrees" => again::<CrewOldWorktreesQuery>(body),
        "crew.cleanOldWorktrees" => again::<CleanCrewOldWorktrees>(body),
        other => panic!("{other}"),
    }
}

/// What the computer answers, read as the phone reads it and written back.
fn answer_again(method: &str, answer: &Value) -> Value {
    match method {
        "crew.inbox" => again::<CrewInbox>(answer),
        "crew.answerAsk" | "crew.dismissAsk" | "crew.openGoalAnew" => again::<CrewGoal>(answer),
        "crew.reviewComments" => again::<CrewReviewComments>(answer),
        "crew.sendBack" | "crew.forkTask" | "crew.handIn" | "crew.approve" => {
            again::<CrewTask>(answer)
        }
        "crew.batch" => again::<CrewBatchResult>(answer),
        "crew.digest" => again::<CrewDigest>(answer),
        "crew.watches" => again::<CrewWatches>(answer),
        "crew.cancelWatch" => again::<CrewWatch>(answer),
        "crew.jobs" => again::<CrewJobs>(answer),
        "crew.stopJob" => again::<CrewJob>(answer),
        "crew.machines" => again::<CrewMachines>(answer),
        "crew.taskDiff" => again::<CrewTaskDiff>(answer),
        "crew.worktrees" | "crew.removeWorktree" => again::<CrewWorktrees>(answer),
        "crew.agents" => again::<CrewAgents>(answer),
        "crew.setAgentChoice" => again::<CrewAgent>(answer),
        "crew.oldWorktrees" | "crew.cleanOldWorktrees" => again::<CrewOldWorktrees>(answer),
        other => panic!("{other}"),
    }
}

#[track_caller]
fn holds(written: &Value, said: &Value, at: &str) {
    match (written, said) {
        (Value::Object(written), Value::Object(said)) => {
            for (name, value) in said {
                let place = format!("{at}.{name}");
                match written.get(name) {
                    Some(found) => holds(found, value, &place),
                    None => assert!(
                        matches!(value, Value::Bool(false)),
                        "{place} was lost: {value}"
                    ),
                }
            }
        }
        (Value::Array(written), Value::Array(said)) => {
            assert_eq!(written.len(), said.len(), "{at}");
            for (index, (written, said)) in written.iter().zip(said).enumerate() {
                holds(written, said, &format!("{at}[{index}]"));
            }
        }
        _ => assert_eq!(written, said, "{at}"),
    }
}

#[test]
fn every_new_method_has_a_body_written_as_a_phone_writes_it_and_an_answer_read_whole() {
    for method in CREW2_METHODS {
        let body = crew2_body(method).unwrap();
        assert_eq!(request_again(method, &body), body, "{method}");
        let answer = crew2_answer_json(method).unwrap();
        holds(&answer_again(method, &answer), &answer, method);
        // Once the method table has it, the codec reads both the same way.
        if let Some(listed) = Method::from_name(method) {
            let request = ApiRequest::decode(listed, body.to_string().as_bytes())
                .unwrap_or_else(|error| panic!("{method}: {error:?}"));
            assert_eq!(request.method(), listed);
            ApiResponse::decode(listed, answer.to_string().as_bytes()).unwrap();
        }
    }
    assert!(crew2_body("crew.overview").is_none());
}

#[test]
fn a_newer_computers_words_and_fields_in_the_new_answers_still_read() {
    fn newer(value: &mut Value) {
        match value {
            Value::Object(fields) => {
                for (name, value) in fields.iter_mut() {
                    let is_word = matches!(
                        name.as_str(),
                        "state"
                            | "kind"
                            | "standing"
                            | "verdict"
                            | "reason"
                            | "actualReason"
                            | "actualCause"
                            | "cause"
                            | "status"
                            | "how"
                            | "day"
                    );
                    if is_word && value.is_string() {
                        *value = json!("addedLater");
                    } else {
                        newer(value);
                    }
                }
                fields.insert("addedLater".to_owned(), json!({ "deep": [1] }));
            }
            Value::Array(list) => list.iter_mut().for_each(newer),
            _ => {}
        }
    }
    for method in CREW2_METHODS {
        let mut answer = crew2_answer_json(method).unwrap();
        newer(&mut answer);
        answer_again(method, &answer);
    }
    let mut value = task2_json();
    newer(&mut value);
    let task: CrewTask = from_json(value);
    assert_eq!(task.notes.standing, Some(CrewReportStanding::Unknown));
    assert_eq!(
        task.wait.unwrap().actual_reason,
        Some(CrewWaitReason::Unknown)
    );
    let condition: CrewCondition = from_json(json!({ "kind": "weather", "sky": "clear" }));
    assert_eq!(condition, CrewCondition::Unknown);
    let mut inbox = crew2_answer_json("crew.inbox").unwrap();
    newer(&mut inbox);
    let inbox: CrewInbox = from_json(inbox);
    assert_eq!(inbox.items[0].kind, CrewInboxKind::Unknown);
    let outcome: CrewBatchOutcome = from_json(json!({ "id": TASK, "reason": "brand_new" }));
    assert_eq!(outcome.reason, Some(CrewRefusal::Unknown));
}

#[test]
fn what_is_new_reads_on_the_types_a_phone_already_had() {
    let task: CrewTask = from_json(task2_json());
    assert_eq!(task.notes.forked_from.as_deref(), Some("ta7k2"));
    assert_eq!(task.notes.hand_in.as_ref().unwrap().position, Some(2));
    let wait = task.wait.as_ref().unwrap();
    assert_eq!(wait.reason, CrewWaitReason::Resting);
    assert_eq!(wait.actual_reason, Some(CrewWaitReason::Quota));
    assert!(matches!(wait.condition, Some(CrewCondition::Log { .. })));
    let command = task.question.as_ref().unwrap().command.as_ref().unwrap();
    assert!(command.has_hidden && command.is_whole());
    holds(&serde_json::to_value(&task).unwrap(), &task2_json(), "task");
    let goal: CrewGoal = from_json(goal2_json());
    assert_eq!(goal.asks.len(), 2);
    assert_eq!(
        goal.lead_changes[0].actual_cause,
        Some(CrewHandoverCause::RecordTooLarge)
    );
    holds(&serde_json::to_value(&goal).unwrap(), &goal2_json(), "goal");
    let project: CrewProject = from_json(project2_json());
    let workflow = project.workflow.as_ref().unwrap();
    assert!(workflow.has_hand_in());
    assert!(workflow.machine_command.as_ref().unwrap().is_cut);
    holds(
        &serde_json::to_value(&project).unwrap(),
        &project2_json(),
        "project",
    );
    let worker: CrewWorker = from_json(worker2_json());
    assert!(worker.standing.holds_new_starts);
    holds(
        &serde_json::to_value(&worker).unwrap(),
        &worker2_json(),
        "worker",
    );
}

/// The old phone reads exactly what it read before.
#[track_caller]
fn folds_to<T: Serialize + DeserializeOwned + ForOlderPhone>(new: Value, old: Value) {
    let mut value: T = from_json(new);
    value.for_older_phone();
    assert_eq!(serde_json::to_value(&value).unwrap(), again::<T>(&old));
    assert_eq!(serde_json::to_value(&value).unwrap(), old);
}

#[test]
fn a_phone_without_crew2_gets_what_it_got_before_byte_for_byte() {
    folds_to::<CrewTask>(task2_json(), task_old_json());
    folds_to::<CrewGoal>(goal2_json(), goal_json());
    folds_to::<CrewProject>(project2_json(), project_json());
    folds_to::<CrewWorker>(worker2_json(), worker_json());
    let detail = |extra: Value| {
        merged(
            json!({
                "task": task_old_json(), "spec": { "text": "寫表單" }, "files": [],
                "history": [
                    { "at": AT, "what": "created" },
                    { "at": AT, "by": "lead", "what": "note" },
                    { "at": AT, "what": "answered" },
                ],
            }),
            extra,
        )
    };
    folds_to::<CrewTaskDetail>(
        detail(json!({
            "task": task2_json(),
            "history": [
                { "at": AT, "what": "created" },
                { "at": AT, "by": "lead", "what": "forked" },
                { "at": AT, "what": "approved" },
            ],
            "reportCard": {
                "standing": "done", "conclusion": "好了", "comments": 2, "at": AT,
                "files": ["docs/a.md"],
            },
            "watches": [crew::watch_json()],
        })),
        detail(json!({})),
    );
    folds_to::<CrewMerge>(
        json!({ "task": task2_json(), "result": "handed_in", "isHandedIn": true }),
        json!({ "task": task_old_json(), "result": "merged", "isHandedIn": true }),
    );
    for (new, old) in [
        (CrewWaitReason::Quota, CrewWaitReason::Resting),
        (CrewWaitReason::Chats, CrewWaitReason::Seat),
        (CrewWaitReason::Condition, CrewWaitReason::Unknown),
        (CrewWaitReason::HandIn, CrewWaitReason::Dependency),
    ] {
        assert_eq!(new.for_older_phone(), old);
    }
    assert_eq!(
        CrewHandoverCause::StartedAnew.for_older_phone(),
        CrewHandoverCause::Unknown
    );
    assert_eq!(
        CrewProblem::OrgSettings.for_older_phone(),
        CrewProblem::CannotStart
    );
    assert_eq!(
        CrewHistoryKind::SentBack.for_older_phone(),
        CrewHistoryKind::Messaged
    );
    assert_eq!(
        CrewMergeResult::Merged.for_older_phone(),
        CrewMergeResult::Merged
    );
    assert!(CrewTaskNotes::default().is_empty());
}

#[test]
fn the_new_events_and_refusals_never_reach_a_phone_without_crew2() {
    for kind in ["inbox", "watch", "job"] {
        let change: CrewChange = from_json(json!({ "kind": kind, "project": "g1a2b3" }));
        assert!(change.is_crew2_only(), "{kind}");
    }
    let mut change: CrewChange = from_json(json!({ "kind": "task", "task": task2_json() }));
    assert!(!change.is_crew2_only());
    change.for_older_phone();
    assert_eq!(
        serde_json::to_value(&change).unwrap(),
        json!({ "kind": "task", "task": task_old_json() })
    );
    let mut refusal = ApiError::Crew {
        reason: CrewRefusal::HandedIn,
        field: None,
        line: None,
    };
    refusal.for_older_phone();
    assert_eq!(
        refusal,
        ApiError::Invalid {
            field: "request".into()
        }
    );
    let mut ended = ApiError::Crew {
        reason: CrewRefusal::Ended,
        field: Some("job".into()),
        line: None,
    };
    ended.for_older_phone();
    assert_eq!(
        ended,
        ApiError::NotFound {
            what: Missing::Conversation
        }
    );
    let mut known = ApiError::Crew {
        reason: CrewRefusal::Paused,
        field: None,
        line: None,
    };
    known.for_older_phone();
    assert!(matches!(
        known,
        ApiError::Crew {
            reason: CrewRefusal::Paused,
            ..
        }
    ));
    let mut missing = ApiError::NotFound {
        what: Missing::Worktree,
    };
    missing.for_older_phone();
    assert_eq!(
        missing,
        ApiError::NotFound {
            what: Missing::Unknown
        }
    );
}

#[test]
fn the_largest_new_values_fit_where_they_go() {
    let long = "字".repeat(limits::CREW_ASK_BYTES / 3);
    let option = "選".repeat(limits::CREW_ASK_OPTION_BYTES / 3);
    let ask = json!({
        "id": "a_1", "goal": GOAL, "kind": "question", "text": { "text": long, "total": 9000 },
        "options": vec![option.clone(); limits::MAX_CREW_ASK_OPTIONS], "recommended": option,
        "at": AT,
    });
    let goal = merged(
        goal2_json(),
        json!({ "asks": vec![ask; limits::MAX_CREW_ASKS] }),
    );
    let goal: CrewGoal = from_json(goal);
    let size = serde_json::to_vec(&goal).unwrap().len();
    assert!(size <= limits::CREW_PAGE_BYTES, "a goal of {size} bytes");
    let path = "a/".repeat(limits::CREW_PATH_BYTES / 2);
    let paths = vec![path; limits::MAX_CREW_SCOPE];
    let task = merged(
        task2_json(),
        json!({
            "scope": paths, "outsideScope": paths, "overlaps": vec![TASK; limits::MAX_CREW_SCOPE],
            "wait": { "holders": vec![TASK; limits::MAX_CREW_HOLDERS] },
            "question": { "command": CrewCommandText::of(&"\u{200b}".repeat(limits::MAX_CREW_COMMAND_CHARS)) },
        }),
    );
    let task: CrewTask = from_json(task);
    let size = serde_json::to_vec(&task).unwrap().len();
    assert!(
        size <= limits::CREW_PAGE_BYTES / 2,
        "a task of {size} bytes"
    );
    let outcomes = CrewBatchResult {
        outcomes: (0..limits::MAX_CREW_BATCH)
            .map(|index| CrewBatchOutcome {
                id: format!("t{index:05}"),
                reason: Some(CrewRefusal::NotTheProjects),
            })
            .collect(),
    };
    assert!(serde_json::to_vec(&outcomes).unwrap().len() <= limits::MAX_BODY_BYTES);
}

#[test]
fn hidden_characters_of_a_command_are_named() {
    assert_eq!(mark_hidden("ls\u{2028}-la"), "ls⟨U+2028⟩-la");
    let shown = CrewCommandText::of("echo ok\u{202e}gnp.exe");
    assert_eq!(
        serde_json::to_value(&shown).unwrap(),
        json!({ "text": "echo ok⟨U+202E⟩gnp.exe", "hasHidden": true })
    );
    let plain: CrewCommandText = from_json(json!({ "text": "pnpm test" }));
    assert!(plain.is_whole() && !plain.has_hidden);
}

#[test]
fn debug_output_leaves_out_what_is_said() {
    let said = "秘密的話";
    let printed = [
        format!(
            "{:?}",
            from_json::<AnswerCrewAsk>(json!({ "goal": GOAL, "ask": "a_1", "answer": said }))
        ),
        format!(
            "{:?}",
            from_json::<ApproveCrewCommand>(
                json!({ "task": TASK, "question": "q_1", "approve": true, "note": said })
            )
        ),
        format!(
            "{:?}",
            from_json::<SendBackCrewReview>(json!({ "task": TASK, "note": said }))
        ),
        format!(
            "{:?}",
            from_json::<ForkCrewTask>(json!({ "key": "k", "task": TASK, "direction": said }))
        ),
        format!(
            "{:?}",
            from_json::<CrewBatch>(
                json!({ "key": "k", "tasks": [TASK], "action": "send", "text": said })
            )
        ),
        format!(
            "{:?}",
            from_json::<HandInCrewTask>(
                json!({ "task": TASK, "step": "mark_rejected", "reason": said })
            )
        ),
        format!("{:?}", CrewCommandText::of(said)),
    ];
    for printed in &printed {
        assert!(!printed.contains(said), "{printed}");
    }
}
