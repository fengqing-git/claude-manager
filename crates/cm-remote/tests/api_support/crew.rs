//! 協作 reduced to one project, one goal and one task: a sound request of every method, in the
//! order of `Method::ALL`, and what the fake computer answers each with.

use cm_remote::api::{ApiRequest, ApiResponse, CrewGoal, CrewProject, CrewTask, Method};
use serde_json::{Value, json};

use super::{AT, INSTANCE, chat_json, from_json};

pub const PROJECT: &str = "g1a2b3";
pub const MEMBER: &str = "m1a2b3";
pub const GOAL: &str = "o1a2b3";
pub const TASK: &str = "t4k2az";
pub const LINEUP: &str = "l1a2b3";

pub fn member_json() -> Value {
    json!({
        "id": MEMBER, "name": "前端", "avatar": { "kind": "icon", "icon": "code", "color": "blue" },
        "worker": { "agent": "a7k2" }, "workerName": "Codex", "isLead": false, "model": "gpt-5.5",
        "effort": "high", "tier": "priority", "seats": 3, "note": "只改前端", "isHeld": false,
    })
}

pub fn project_json() -> Value {
    json!({
        "id": PROJECT, "name": "網站", "fromAccount": INSTANCE, "fromAccountName": "Work",
        "folders": [{ "id": "f1", "name": "app", "location": "~/Developer" }],
        "members": [member_json()], "capacities": [{ "name": "建置", "limit": 3 }],
        "askBeforeLanding": true, "handbookChangedAt": AT, "createdAt": AT, "updatedAt": AT,
    })
}

pub fn goal_json() -> Value {
    json!({
        "id": GOAL, "project": PROJECT, "title": "登入頁",
        "folder": { "id": "f1", "name": "app", "location": "~/Developer" },
        "state": "waiting",
        "waiting": {
            "reason": "folder_not_shared",
            "why": "wider_folder",
            "worker": { "worker": { "account": INSTANCE }, "name": "Work" },
            "wider": {
                "folder": { "id": "f2", "name": "Developer", "location": "~" },
                "account": INSTANCE, "name": "Work",
            },
        },
        "need": "folder",
        "lead": { "worker": { "account": INSTANCE }, "name": "Work" },
        "delay": { "reason": "handover", "since": AT, "cause": "weekly_limit" },
        "waitingMessages": [{ "key": "k1", "text": "先做登入", "images": 1, "at": AT }],
        "newsWaits": true, "chat": chat_json(), "isChatLive": true, "menuSince": AT,
        "leadChanges": [{
            "to": { "worker": { "account": INSTANCE }, "name": "Work" },
            "contextLost": true, "at": AT,
        }],
        "branch": "cm/goal/o1a2b3",
        "landing": {
            "state": "blocked", "into": "main", "ahead": 2, "problem": "dirty",
            "files": ["src/a.rs"],
        },
        "counts": { "needsYou": 1, "working": 2, "waiting": 3, "forLead": 4, "closed": 5 },
        "isArchived": false, "createdAt": AT, "updatedAt": AT,
    })
}

pub fn task_json() -> Value {
    json!({
        "id": TASK, "goal": GOAL, "project": PROJECT, "title": "登入表單", "ref": "#12",
        "member": MEMBER, "memberName": "前端", "worker": { "agent": "a7k2" },
        "workerName": "Codex", "model": "gpt-5.5-codex", "modelName": "GPT-5.5-Codex",
        "effort": "xhigh", "takesEffort": false, "tier": "priority", "tierName": "Fast",
        "state": "asking", "next": "you",
        "question": {
            "id": "q_1", "text": { "text": "用哪個？", "total": 9000 }, "options": ["A", "B"],
            "to": "you", "at": AT,
        },
        "summary": "做了一半", "dependsOn": ["ta7k2"], "uses": ["建置"], "workspace": "own",
        "branch": "cm/login-t4k2az", "changes": { "files": 2, "insertions": 30, "deletions": 4 },
        "isChatLive": false, "hasTranscript": true, "isLive": true, "canContinue": true,
        "unread": 1, "createdAt": AT, "startedAt": AT, "since": AT,
    })
}

pub fn worker_json() -> Value {
    json!({
        "worker": { "account": INSTANCE }, "name": "Work", "kind": "account", "state": "resting",
        "until": AT,
        "windows": [{
            "window": "five_hour", "minutes": 300, "source": "claude_code", "usedPercent": 100,
            "resetsAt": AT, "isLimited": true, "isStale": false, "observedAt": AT,
        }],
        "running": [TASK], "leading": [GOAL], "isLive": true,
        "desktop": { "state": "unavailable", "problem": "needs_authorization" },
        "engine": "cli",
    })
}

pub fn lineup_json() -> Value {
    json!({
        "id": LINEUP, "project": PROJECT, "goal": GOAL, "intro": "這個目標需要兩位",
        "cards": [{
            "member": {
                "name": "後端", "worker": { "account": INSTANCE }, "isLead": false, "seats": 2,
            },
            "workerName": "Work", "reason": "要寫 API", "exists": false,
        }],
        "state": "pending", "createdAt": AT,
    })
}

pub fn project() -> CrewProject {
    from_json(project_json())
}

pub fn goal() -> CrewGoal {
    from_json(goal_json())
}

pub fn task() -> CrewTask {
    from_json(task_json())
}

/// The member card a phone writes.
fn card() -> Value {
    json!({
        "name": "後端", "worker": { "account": INSTANCE },
        "avatar": { "kind": "text", "text": "後", "color": "green" },
        "isLead": true, "seats": 2, "engine": "desktop",
    })
}

/// What a phone asks with each method of 協作.
pub fn body(method: Method) -> Option<Value> {
    Some(match method {
        Method::CrewOverview => json!({}),
        Method::WatchCrew => json!({}),
        Method::UnwatchCrew => json!({}),
        Method::CrewGoals => json!({ "project": PROJECT, "isArchived": true, "limit": 10 }),
        Method::CrewGoal => json!({ "goal": GOAL }),
        Method::CrewTasks => json!({ "goal": GOAL, "closed": true, "text": "登入" }),
        Method::CrewTaskDetail => json!({ "task": TASK }),
        Method::CrewTaskText => json!({ "task": TASK, "of": "report", "offset": 10 }),
        Method::CrewTranscript => json!({ "task": TASK, "after": 3 }),
        Method::FollowCrewTask => json!({ "task": TASK }),
        Method::UnfollowCrewTask => json!({ "task": TASK }),
        Method::CrewHandbook => json!({ "project": PROJECT }),
        Method::CrewMemberImage => {
            json!({ "project": PROJECT, "member": MEMBER, "version": "00ff" })
        }
        Method::CrewHostUsage => json!({}),
        Method::CrewLineups => json!({ "project": PROJECT }),
        Method::CrewFolders => json!({}),
        Method::CrewChoices => json!({ "worker": { "agent": "a7k2" } }),
        Method::StopCrewTask => json!({ "task": TASK }),
        Method::StopCrewGoal => json!({ "goal": GOAL }),
        Method::PauseCrew => json!({}),
        Method::HoldCrewMember => {
            json!({ "project": PROJECT, "member": MEMBER, "isHeld": true })
        }
        Method::ResumeCrew => json!({}),
        Method::StartCrewGoal => json!({
            "key": "k-goal", "project": PROJECT, "text": "做登入頁", "images": ["i_1"],
            "folder": "f1", "lead": MEMBER,
        }),
        Method::OpenCrewGoal => json!({ "goal": GOAL }),
        Method::SendCrewGoal => json!({ "goal": GOAL, "key": "k-say", "text": "先做表單" }),
        Method::UpdateCrewGoal => json!({ "goal": GOAL, "title": "登入", "isArchived": false }),
        Method::LandCrewGoal => json!({ "goal": GOAL }),
        Method::SendCrewTask => json!({
            "key": "k-task", "task": TASK, "text": "改用 B", "interrupt": true,
        }),
        Method::AnswerCrewTask => json!({ "task": TASK, "question": "q_1", "answer": "B" }),
        Method::MoveCrewTask => json!({ "task": TASK, "member": MEMBER }),
        Method::MergeCrewTasks => json!({ "tasks": [TASK] }),
        Method::CloseCrewTask => json!({ "task": TASK, "how": "discarded" }),
        Method::CreateCrewProject => json!({
            "key": "k-project", "name": "網站", "folders": ["f1"], "lead": INSTANCE,
        }),
        Method::UpdateCrewProject => json!({
            "project": PROJECT, "folders": ["f1", "f2"],
            "capacities": [{ "name": "建置", "limit": 3 }], "askBeforeLanding": true,
        }),
        Method::DeleteCrewProject => json!({ "project": PROJECT }),
        Method::AddCrewMember => {
            json!({ "key": "k-member", "project": PROJECT, "member": card() })
        }
        Method::UpdateCrewMember => {
            json!({ "project": PROJECT, "id": MEMBER, "member": card() })
        }
        Method::RemoveCrewMember => json!({ "project": PROJECT, "member": MEMBER }),
        Method::MoveCrewMember => {
            json!({ "project": PROJECT, "member": MEMBER, "before": "m00002" })
        }
        Method::SetCrewMemberImage => json!({ "project": PROJECT, "member": MEMBER }),
        Method::SetCrewHandbook => json!({ "project": PROJECT, "text": "先跑測試" }),
        Method::GiveCrewFolder => {
            json!({ "project": PROJECT, "folder": "f2", "account": INSTANCE })
        }
        Method::EndCrewRest => json!({ "worker": { "account": INSTANCE } }),
        Method::ApplyCrewLineup => json!({ "lineup": LINEUP, "members": [card()] }),
        Method::DismissCrewLineup => json!({ "lineup": LINEUP }),
        Method::BeginCrewImage => json!({
            "for": { "kind": "goal", "goal": GOAL }, "mediaType": "image/png", "bytes": 8,
        }),
        Method::FinishCrewImage => json!({ "upload": "u1" }),
        _ => return None,
    })
}

/// A sound request of every method of 協作, in the order of `Method::ALL`.
pub fn sound_requests() -> Vec<ApiRequest> {
    Method::ALL
        .iter()
        .filter_map(|method| Some((*method, body(*method)?)))
        .map(|(method, body)| {
            ApiRequest::decode(method, body.to_string().as_bytes())
                .unwrap_or_else(|error| panic!("{method:?}: {error:?}"))
        })
        .collect()
}

/// What the computer answers each method of 協作 with, all of it said.
pub fn answer_json(method: Method) -> Value {
    let pause = json!({ "isPaused": true, "since": AT, "held": 2, "waiting": 1 });
    match method {
        Method::CrewOverview => json!({
            "pause": pause, "projects": [project_json()], "workers": [worker_json()],
            "goals": [goal_json()], "tasks": [task_json()], "lineups": [lineup_json()],
            "next": "o-2",
        }),
        Method::WatchCrew | Method::FollowCrewTask => {
            json!({ "subscription": 4, "sequence": 1 })
        }
        Method::CrewGoals => json!({ "goals": [goal_json()], "next": "c-1" }),
        Method::CrewTasks => json!({ "tasks": [task_json()], "next": "c-1", "total": 12 }),
        Method::CrewTaskDetail => json!({
            "task": task_json(), "spec": { "text": "寫表單" }, "model": "gpt-5.5",
            "report": { "text": "完成", "total": 70_000 }, "kept": "有未提交的檔案",
            "files": [{ "path": "src/a.rs", "added": 3, "removed": 1 }], "filesTotal": 300,
            "history": [{ "at": AT, "by": "lead", "what": "created" }],
        }),
        Method::CrewTaskText => json!({ "text": "報告", "next": 20 }),
        Method::CrewTranscript => json!({
            "task": TASK,
            "events": [
                { "seq": 4, "at": AT, "item": { "kind": "text", "text": { "text": "好" } } },
                { "seq": 5, "at": AT, "item": {
                    "kind": "tool", "id": "c1", "name": "Bash", "category": "command",
                    "target": "npm test",
                } },
            ],
            "from": 4, "to": 6, "next": 6, "hasEarlier": true, "hasLater": false,
        }),
        Method::CrewHandbook | Method::SetCrewHandbook => json!({
            "project": PROJECT, "text": "先跑測試", "updatedAt": AT, "by": "lead",
            "before": "以前的",
        }),
        Method::CrewMemberImage => json!({ "version": "00ff" }),
        Method::CrewHostUsage => json!({
            "memoryTotal": 16_000_000_000_u64, "memoryAvailable": 6_000_000_000_u64,
            "memoryReserve": 1_700_000_000_u64, "cpuPercent": 42, "agentsRunning": 2,
            "tasksWaitingForMemory": 1, "observedAt": AT,
        }),
        Method::CrewLineups => json!({ "lineups": [lineup_json()] }),
        Method::CrewFolders => {
            json!({ "folders": [{ "id": "f1", "name": "app", "location": "~/Developer" }] })
        }
        Method::CrewChoices => json!({
            "models": [{
                "id": "gpt-5.5", "label": "GPT-5.5", "efforts": ["low", "high"],
                "tiers": [{ "id": "priority", "label": "Fast", "description": "1.5x usage" }],
            }],
            "defaultModel": "gpt-5.5", "isUnreadable": false,
            "engines": [{ "engine": "cli", "isReady": true },
                { "engine": "desktop", "isReady": false, "problem": "needs_authorization" }],
            "engine": "cli",
        }),
        Method::StopCrewTask
        | Method::AnswerCrewTask
        | Method::MoveCrewTask
        | Method::CloseCrewTask => task_json(),
        Method::SendCrewTask => {
            json!({ "id": "s1", "when": "interrupts", "state": "sent", "task": task_json() })
        }
        Method::MergeCrewTasks => json!({ "merges": [{
            "task": task_json(), "result": "conflict", "files": ["src/a.rs"], "reason": "衝突",
        }] }),
        Method::CrewGoal
        | Method::StopCrewGoal
        | Method::StartCrewGoal
        | Method::OpenCrewGoal
        | Method::SendCrewGoal
        | Method::UpdateCrewGoal
        | Method::LandCrewGoal => goal_json(),
        Method::PauseCrew | Method::ResumeCrew => pause,
        Method::HoldCrewMember
        | Method::CreateCrewProject
        | Method::UpdateCrewProject
        | Method::AddCrewMember
        | Method::UpdateCrewMember
        | Method::RemoveCrewMember
        | Method::MoveCrewMember
        | Method::SetCrewMemberImage => project_json(),
        Method::EndCrewRest => worker_json(),
        Method::ApplyCrewLineup | Method::DismissCrewLineup => lineup_json(),
        Method::BeginCrewImage => json!({ "upload": "u1", "partBytes": 1024 }),
        Method::FinishCrewImage => json!({ "id": "i_1" }),
        _ => json!({}),
    }
}

pub fn answer(method: Method) -> ApiResponse {
    ApiResponse::decode(method, answer_json(method).to_string().as_bytes())
        .unwrap_or_else(|error| panic!("{method:?}: {error}"))
}
