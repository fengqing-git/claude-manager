//! An account's list reduced to one project with a conversation, a sub-session and a subagent: a
//! sound request of every method of the list, in the order of `Method::ALL`, and what the fake
//! computer answers each with.

use cm_remote::api::{ApiRequest, ApiResponse, Method};
use serde_json::{Value, json};

use super::{AT, INSTANCE, SESSION, chat_json};

pub const PROJECT: &str = "j0123456789abcdef01234567";
pub const CHILD: &str = "44444444-2222-4333-8444-555555555555";

/// What a phone asks with each method of the list.
pub fn body(method: Method) -> Option<Value> {
    Some(match method {
        Method::GetList => json!({ "account": INSTANCE, "rows": 8 }),
        Method::ListRows => {
            json!({ "account": INSTANCE, "project": PROJECT, "offset": 8, "limit": 20 })
        }
        Method::WatchList => json!({ "account": INSTANCE }),
        Method::UnwatchList => json!({}),
        Method::ListPath => json!({ "account": INSTANCE, "project": PROJECT }),
        Method::RenameChat => json!({ "chat": chat_json(), "title": "登入頁的錯誤處理" }),
        Method::PinChat => json!({ "chat": chat_json(), "pinned": true }),
        Method::MoveProject => {
            json!({ "account": INSTANCE, "project": PROJECT, "direction": "up" })
        }
        Method::ResetProjectOrder => json!({ "account": INSTANCE }),
        Method::DeleteChat => json!({ "chat": chat_json(), "confirm": true }),
        Method::StartInProject => json!({
            "account": INSTANCE, "project": PROJECT, "key": "k-here", "text": "寫 README",
        }),
        _ => return None,
    })
}

/// A sound request of every method of the list, in the order of `Method::ALL`.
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

pub fn project_json() -> Value {
    json!({
        "id": PROJECT, "name": "app", "hint": "Work", "isThisComputer": false,
        "isLinuxOnly": false, "conversations": 1, "updatedAt": AT, "rev": 7,
    })
}

/// The conversation, waiting for an answer, with a subagent at work.
pub fn row_json() -> Value {
    json!({
        "chat": chat_json(), "project": PROJECT, "title": "修正登入頁", "titleFrom": "custom",
        "isCustom": true, "automatic": "Fix the login page", "pin": 0, "createdAt": AT,
        "updatedAt": AT, "state": "needsApproval",
        "need": { "kind": "approval", "tool": "Bash", "subject": "npm test" }, "askedBy": "claude",
        "isUnseen": false, "isBackground": false, "isLinuxOnly": false, "worktree": "fix-login",
        "origin": { "kind": "account", "account": INSTANCE }, "said": "Fix the login page",
        "tasks": [{
            "id": "toolu_1", "kind": "agent", "name": "Look for the handler", "agent": "Explore",
            "tool": "Grep", "model": "haiku", "startedAt": AT,
        }],
        "moreTasks": 2, "rev": 7,
    })
}

/// A sub-session of it, that nothing runs.
pub fn child_json() -> Value {
    json!({
        "chat": { "instance": INSTANCE, "session": CHILD }, "project": PROJECT,
        "parent": SESSION, "title": "Write the tests", "titleFrom": "given", "isCustom": false,
        "updatedAt": AT, "state": "finished", "isUnseen": true, "isBackground": false,
        "isLinuxOnly": false, "rev": 6,
    })
}

pub fn summary_json() -> Value {
    json!({
        "source": "live", "isPartial": false, "isArranged": true, "hiddenBackground": 3,
        "readAt": AT,
    })
}

/// What the computer answers each method of the list with, all of it said.
pub fn answer_json(method: Method) -> Value {
    match method {
        Method::GetList => json!({
            "account": INSTANCE, "background": false, "revision": 7, "summary": summary_json(),
            "projects": [project_json()], "rows": [row_json(), child_json()],
        }),
        Method::ListRows => json!({
            "project": PROJECT, "revision": 7, "rows": [child_json()], "next": 9,
        }),
        Method::WatchList => json!({ "subscription": 5, "sequence": 1 }),
        Method::ListPath => json!({ "path": "~/Developer/app" }),
        Method::DeleteChat => json!({ "removed": 3 }),
        Method::StartInProject => json!({ "chat": chat_json() }),
        _ => json!({}),
    }
}

pub fn answer(method: Method) -> ApiResponse {
    ApiResponse::decode(method, answer_json(method).to_string().as_bytes())
        .unwrap_or_else(|error| panic!("{method:?}: {error}"))
}
