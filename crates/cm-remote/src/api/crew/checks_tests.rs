use serde_json::{Value, json};

use super::*;
use crate::api::limits::{
    MAX_CREW_BATCH, MAX_CREW_MESSAGE_BYTES, MAX_CREW_REVIEW_COMMENTS, MAX_CREW_TEMPLATE_PARTS,
};
use crate::api::{AddCrewMember, ApproveCrewCommand, SendCrewGoal, UpdateCrewProject};

const PROJECT: &str = "g1a2b3";
const GOAL: &str = "o1a2b3";
const TASK: &str = "t4k2az";
const MEMBER: &str = "m1a2b3";

fn read<T: PhoneRequest>(body: &Value) -> Result<T, ApiError> {
    T::parse(&serde_json::to_vec(body).unwrap()).map_err(|error| error.to_api_error())
}

fn refused<T: PhoneRequest + std::fmt::Debug>(body: Value) -> ApiError {
    read::<T>(&body).expect_err(&body.to_string())
}

fn invalid(field: &str) -> ApiError {
    ApiError::invalid(field)
}

/// Every new request a sound body of, with each of its fields the computer reads.
pub(crate) fn sound() -> Vec<(&'static str, Value)> {
    vec![
        ("crew.inbox", json!({ "project": PROJECT, "after": "p2" })),
        (
            "crew.answerAsk",
            json!({ "goal": GOAL, "ask": "a_1", "answer": "用 A\n因為比較快" }),
        ),
        ("crew.dismissAsk", json!({ "goal": GOAL, "ask": "a_1" })),
        (
            "crew.reviewComments",
            json!({ "task": TASK, "after": "c2" }),
        ),
        (
            "crew.sendBack",
            json!({ "task": TASK, "comments": [0, 2], "note": "先修這兩條" }),
        ),
        (
            "crew.forkTask",
            json!({ "key": "k1", "task": TASK, "direction": "改用伺服器端", "member": MEMBER }),
        ),
        (
            "crew.batch",
            json!({ "key": "k2", "tasks": [TASK, "ta7k2"], "action": "close", "how": "kept" }),
        ),
        (
            "crew.digest",
            json!({ "project": PROJECT, "day": "yesterday", "after": "d2" }),
        ),
        (
            "crew.handIn",
            json!({ "task": TASK, "step": "mark_merged", "commit": "0a1b2c3d" }),
        ),
        ("crew.watches", json!({ "project": PROJECT })),
        ("crew.cancelWatch", json!({ "watch": "w_7" })),
        ("crew.jobs", json!({ "project": PROJECT, "after": "j2" })),
        (
            "crew.stopJob",
            json!({ "project": PROJECT, "job": "job_3" }),
        ),
        ("crew.machines", json!({ "project": PROJECT })),
        ("crew.openGoalAnew", json!({ "goal": GOAL })),
        (
            "crew.taskDiff",
            json!({ "task": TASK, "file": "f12", "after": "h2" }),
        ),
        (
            "crew.approve",
            json!({ "task": TASK, "question": "q_1", "approve": true, "note": "只這一次" }),
        ),
        (
            "crew.worktrees",
            json!({ "project": PROJECT, "after": "w2" }),
        ),
        (
            "crew.removeWorktree",
            json!({ "project": PROJECT, "id": "wt_4", "confirm": true, "unmerged": true }),
        ),
        ("crew.agents", json!({ "project": PROJECT })),
        (
            "crew.setAgentChoice",
            json!({ "project": PROJECT, "agent": "a7k2", "model": "gpt-5.5", "effort": "high" }),
        ),
        ("crew.oldWorktrees", json!({ "project": PROJECT })),
        (
            "crew.cleanOldWorktrees",
            json!({ "project": PROJECT, "confirm": true }),
        ),
    ]
}

/// Reads the sound body of `method` as its request type does.
fn reads(method: &str, body: &Value) -> Result<(), ApiError> {
    match method {
        "crew.inbox" => read::<GetCrewInbox>(body).map(drop),
        "crew.answerAsk" => read::<AnswerCrewAsk>(body).map(drop),
        "crew.dismissAsk" => read::<DismissCrewAsk>(body).map(drop),
        "crew.reviewComments" => read::<CrewReviewCommentsQuery>(body).map(drop),
        "crew.sendBack" => read::<SendBackCrewReview>(body).map(drop),
        "crew.forkTask" => read::<ForkCrewTask>(body).map(drop),
        "crew.batch" => read::<CrewBatch>(body).map(drop),
        "crew.digest" => read::<CrewDigestQuery>(body).map(drop),
        "crew.handIn" => read::<HandInCrewTask>(body).map(drop),
        "crew.watches" => read::<CrewWatchesQuery>(body).map(drop),
        "crew.cancelWatch" => read::<CancelCrewWatch>(body).map(drop),
        "crew.jobs" => read::<CrewJobsQuery>(body).map(drop),
        "crew.stopJob" => read::<StopCrewJob>(body).map(drop),
        "crew.machines" => read::<CrewMachinesQuery>(body).map(drop),
        "crew.openGoalAnew" => read::<OpenCrewGoalAnew>(body).map(drop),
        "crew.taskDiff" => read::<CrewTaskDiffQuery>(body).map(drop),
        "crew.approve" => read::<ApproveCrewCommand>(body).map(drop),
        "crew.worktrees" => read::<CrewWorktreesQuery>(body).map(drop),
        "crew.removeWorktree" => read::<RemoveCrewWorktree>(body).map(drop),
        "crew.agents" => read::<CrewAgentsQuery>(body).map(drop),
        "crew.setAgentChoice" => read::<SetCrewAgentChoice>(body).map(drop),
        "crew.oldWorktrees" => read::<CrewOldWorktreesQuery>(body).map(drop),
        "crew.cleanOldWorktrees" => read::<CleanCrewOldWorktrees>(body).map(drop),
        other => panic!("{other} is not a new method"),
    }
}

#[test]
fn every_new_request_reads_whole_and_refuses_a_field_it_does_not_know() {
    for (method, body) in sound() {
        assert_eq!(reads(method, &body), Ok(()), "{method}");
        let mut extra = body.clone();
        extra["teleport"] = json!(true);
        assert_eq!(reads(method, &extra), Err(invalid("body")), "{method}");
    }
}

#[test]
fn ids_cursors_and_keys_are_held_to_their_shapes() {
    for (method, body) in sound() {
        for field in [
            "project", "goal", "task", "after", "key", "ask", "watch", "job",
        ] {
            if body.get(field).is_none() {
                continue;
            }
            let mut bad = body.clone();
            bad[field] = json!("../x");
            assert!(reads(method, &bad).is_err(), "{method} {field}");
        }
    }
    assert_eq!(
        refused::<RemoveCrewWorktree>(json!({ "project": PROJECT, "id": "a/b", "confirm": true })),
        invalid("id")
    );
    assert_eq!(
        refused::<SetCrewAgentChoice>(json!({ "project": PROJECT, "agent": "a 7" })),
        invalid("agent")
    );
    assert_eq!(
        refused::<CrewTaskDiffQuery>(json!({ "task": TASK, "after": "h2" })),
        invalid("after")
    );
}

#[test]
fn words_to_a_conversation_hold_no_control_characters_and_no_slash_command() {
    let answer = |text: &str| json!({ "goal": GOAL, "ask": "a_1", "answer": text });
    assert_eq!(
        refused::<AnswerCrewAsk>(answer("ok\u{1b}[2K")),
        invalid("answer")
    );
    assert_eq!(
        refused::<AnswerCrewAsk>(answer("  /clear")),
        ApiError::unsupported("slashCommand")
    );
    assert!(read::<AnswerCrewAsk>(&answer("/Users/me/app/new.png")).is_ok());
    assert_eq!(refused::<AnswerCrewAsk>(answer(" \n ")), invalid("answer"));
    assert_eq!(
        refused::<AnswerCrewAsk>(answer(&"字".repeat(MAX_CREW_MESSAGE_BYTES))),
        ApiError::too_large("answer", MAX_CREW_MESSAGE_BYTES)
    );
    let fork = |direction: &str| json!({ "key": "k1", "task": TASK, "direction": direction });
    assert_eq!(
        refused::<ForkCrewTask>(fork("/model opus")),
        ApiError::unsupported("slashCommand")
    );
    assert_eq!(refused::<ForkCrewTask>(fork("")), invalid("direction"));
    let note = json!({ "task": TASK, "question": "q_1", "approve": false, "note": "no\u{7}" });
    assert_eq!(refused::<ApproveCrewCommand>(note), invalid("note"));
}

#[test]
fn words_to_a_goal_may_open_with_a_path_but_are_no_command() {
    let say = |text: &str| json!({ "goal": GOAL, "key": "k-say", "text": text });
    for words in [
        "/Users/me/app/out.log says why",
        " \n/srv/site/",
        "fix /login",
    ] {
        assert!(read::<SendCrewGoal>(&say(words)).is_ok(), "{words:?}");
    }
    for command in ["/clear", " \n/model opus", "\u{feff}/logout", "/"] {
        assert_eq!(
            refused::<SendCrewGoal>(say(command)),
            ApiError::unsupported("slashCommand"),
            "{command:?}"
        );
    }
}

#[test]
fn a_batch_carries_what_its_action_needs_and_nothing_else() {
    let batch = |extra: Value| {
        let mut body = json!({ "key": "k2", "tasks": [TASK] });
        body.as_object_mut()
            .unwrap()
            .extend(extra.as_object().unwrap().clone());
        body
    };
    for sound in [
        json!({ "action": "send", "text": "先停一下" }),
        json!({ "action": "close", "how": "accepted" }),
        json!({ "action": "move", "member": MEMBER }),
        json!({ "action": "stop" }),
        json!({ "action": "first" }),
        json!({ "action": "continue" }),
    ] {
        assert!(read::<CrewBatch>(&batch(sound.clone())).is_ok(), "{sound}");
    }
    for (body, field) in [
        (json!({ "action": "send" }), "text"),
        (json!({ "action": "stop", "text": "x" }), "text"),
        (json!({ "action": "close", "how": "discarded" }), "how"),
        (json!({ "action": "close", "how": "merged" }), "how"),
        (json!({ "action": "move" }), "member"),
        (json!({ "action": "move", "member": "x" }), "member"),
    ] {
        assert_eq!(
            refused::<CrewBatch>(batch(body.clone())),
            invalid(field),
            "{body}"
        );
    }
    assert_eq!(
        refused::<CrewBatch>(batch(json!({ "action": "teleport" }))),
        invalid("body")
    );
    let many: Vec<String> = (0..=MAX_CREW_BATCH).map(|n| format!("t{n:05}")).collect();
    assert_eq!(
        refused::<CrewBatch>(json!({ "key": "k", "tasks": many, "action": "stop" })),
        ApiError::too_large("tasks", MAX_CREW_BATCH)
    );
    assert_eq!(
        refused::<CrewBatch>(json!({ "key": "k", "tasks": [TASK, TASK], "action": "stop" })),
        invalid("tasks")
    );
    assert_eq!(
        refused::<CrewBatch>(json!({ "key": "k", "tasks": [], "action": "stop" })),
        invalid("tasks")
    );
}

#[test]
fn a_hand_in_step_carries_only_what_belongs_to_it() {
    let step = |body: Value| read::<HandInCrewTask>(&body);
    assert!(step(json!({ "task": TASK, "step": "withdraw" })).is_ok());
    assert!(step(json!({ "task": TASK, "step": "release" })).is_ok());
    assert!(step(json!({ "task": TASK, "step": "mark_rejected", "reason": "CI 失敗" })).is_ok());
    assert_eq!(
        step(json!({ "task": TASK, "step": "withdraw", "reason": "x" })),
        Err(invalid("reason"))
    );
    assert_eq!(
        step(json!({ "task": TASK, "step": "mark_rejected", "commit": "0a1b2c3d" })),
        Err(invalid("commit"))
    );
    assert_eq!(
        step(json!({ "task": TASK, "step": "mark_merged", "commit": "main" })),
        Err(invalid("commit"))
    );
    assert_eq!(
        step(json!({ "task": TASK, "step": "dont_wait" })),
        Err(invalid("body"))
    );
}

#[test]
fn what_cannot_be_undone_needs_the_person_to_have_said_so() {
    assert_eq!(
        refused::<RemoveCrewWorktree>(
            json!({ "project": PROJECT, "id": "wt_4", "confirm": false })
        ),
        invalid("confirm")
    );
    assert_eq!(
        refused::<RemoveCrewWorktree>(json!({ "project": PROJECT, "id": "wt_4" })),
        invalid("body")
    );
    assert_eq!(
        refused::<CleanCrewOldWorktrees>(json!({ "project": PROJECT, "confirm": false })),
        invalid("confirm")
    );
}

#[test]
fn a_review_goes_back_with_comments_it_holds() {
    let send = |comments: Value| json!({ "task": TASK, "comments": comments });
    assert!(read::<SendBackCrewReview>(&send(json!([]))).is_ok());
    assert_eq!(
        refused::<SendBackCrewReview>(send(json!([1, 1]))),
        invalid("comments")
    );
    assert_eq!(
        refused::<SendBackCrewReview>(send(json!([MAX_CREW_REVIEW_COMMENTS]))),
        invalid("comments")
    );
}

#[test]
fn a_project_takes_no_command_and_at_most_three_spare_worktrees() {
    for field in [
        "handIn",
        "memberCommands",
        "machineCommand",
        "status",
        "command",
    ] {
        let body = json!({ "project": PROJECT, field: "rm -rf /" });
        assert_eq!(
            read::<UpdateCrewProject>(&body),
            Err(invalid("body")),
            "{field}"
        );
    }
    let update = |spare: u32| json!({ "project": PROJECT, "keepMergedWorktrees": true, "spareWorktrees": spare });
    assert!(read::<UpdateCrewProject>(&update(3)).is_ok());
    assert_eq!(
        read::<UpdateCrewProject>(&update(4)),
        Err(invalid("spareWorktrees"))
    );
}

#[test]
fn a_cards_spec_template_and_sections_are_bounded() {
    let card = |extra: Value| {
        let mut member = json!({ "name": "前端", "worker": { "agent": "a7k2" } });
        member
            .as_object_mut()
            .unwrap()
            .extend(extra.as_object().unwrap().clone());
        json!({ "key": "k1", "project": PROJECT, "member": member })
    };
    assert!(
        read::<AddCrewMember>(&card(json!({
            "specTemplate": ["要做什麼", "怎麼驗"], "handbookSections": ["部署"],
        })))
        .is_ok()
    );
    let too_many: Vec<String> = (0..=MAX_CREW_TEMPLATE_PARTS)
        .map(|n| n.to_string())
        .collect();
    assert_eq!(
        read::<AddCrewMember>(&card(json!({ "specTemplate": too_many }))),
        Err(ApiError::too_large("specTemplate", MAX_CREW_TEMPLATE_PARTS))
    );
    for parts in [json!(["a", "a"]), json!([" "]), json!(["x".repeat(41)])] {
        assert_eq!(
            read::<AddCrewMember>(&card(json!({ "specTemplate": parts }))),
            Err(invalid("specTemplate"))
        );
    }
    assert_eq!(
        read::<AddCrewMember>(&card(json!({ "handbookSections": ["a\u{0}"] }))),
        Err(invalid("handbookSections"))
    );
}

#[test]
fn words_a_request_names_must_be_known_ones() {
    assert_eq!(
        refused::<CrewDigestQuery>(json!({ "project": PROJECT, "day": "tomorrow" })),
        invalid("body")
    );
    assert_eq!(
        refused::<SetCrewAgentChoice>(
            json!({ "project": PROJECT, "agent": "a7k2", "model": "x\ny" })
        ),
        invalid("model")
    );
}
