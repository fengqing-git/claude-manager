//! What the second phone version added to a conversation, reduced to the fake computer's one
//! conversation: a sound request of every such method, in the order of `Method::ALL`; what the
//! fake computer answers each with; and what a phone of this version asks for and is given.

use cm_chat_proto::Capability;
use cm_remote::api::{ApiRequest, ApiResponse, Granted, Method, PhoneFeature};
use serde_json::{Value, json};

use super::list::PROJECT;
use super::{AT, INSTANCE, chat_json, from_json};

/// A background task of the conversation's panel.
pub const TASK: &str = "toolu_task_1";
/// A worktree of the project.
pub const WORKTREE: &str = "w1";

/// What a phone of this version is given by a computer that serves all of it.
pub fn granted() -> Granted {
    Granted::new(
        Capability::PHONE,
        Capability::PHONE,
        PhoneFeature::ALL,
        PhoneFeature::ALL,
    )
}

/// The `computer.get` of a phone of this version: everything it takes beyond the first.
pub fn hello() -> Value {
    let mut capabilities: Vec<Capability> = Capability::V1.to_vec();
    capabilities.extend(Capability::PHONE);
    json!({
        "chat": { "protocol": 1, "capabilities": capabilities },
        "features": PhoneFeature::ALL,
    })
}

/// What a phone asks with each method a conversation gained.
pub fn body(method: Method) -> Option<Value> {
    Some(match method {
        Method::ToolDetail => json!({ "chat": chat_json(), "item": "i-tool", "offset": 0 }),
        Method::ChatPanel | Method::WatchPanel => json!({ "chat": chat_json() }),
        Method::UnwatchPanel => json!({}),
        Method::RefreshPanel => json!({ "chat": chat_json(), "part": "usage" }),
        Method::ChatSetting => json!({
            "chat": chat_json(), "key": "k-fast", "action": { "kind": "fast", "isOn": true },
        }),
        Method::StopChatTask => json!({ "chat": chat_json(), "task": TASK, "key": "k-stop" }),
        Method::TaskOutput => json!({ "chat": chat_json(), "task": TASK, "offset": 0 }),
        Method::ChatFiles => json!({ "chat": chat_json(), "query": "src/ma" }),
        Method::BranchChat => json!({
            "chat": chat_json(), "key": "k-branch", "kind": "fork", "from": "i-user",
        }),
        Method::EndChat => json!({ "chat": chat_json(), "key": "k-end" }),
        Method::ListWorktrees => json!({ "account": INSTANCE, "project": PROJECT }),
        Method::WorktreeStatus => json!({ "account": INSTANCE, "worktree": WORKTREE }),
        Method::RemoveWorktree => json!({
            "account": INSTANCE, "worktree": WORKTREE, "key": "k-remove", "confirm": true,
        }),
        _ => return None,
    })
}

/// A sound request of every method a conversation gained, in the order of `Method::ALL`, as a
/// session given all of it reads them.
pub fn sound_requests() -> Vec<ApiRequest> {
    Method::ALL
        .iter()
        .filter_map(|method| Some((*method, body(*method)?)))
        .map(|(method, body)| {
            ApiRequest::decode_granted(method, body.to_string().as_bytes(), &granted())
                .unwrap_or_else(|error| panic!("{method:?}: {error:?}"))
        })
        .collect()
}

/// The conversation's panel with something in every part.
pub fn panel_json() -> Value {
    json!({
        "chat": chat_json(),
        "revision": 3,
        "plan": [
            { "content": "讀登入頁的程式", "status": "completed" },
            { "content": "補上錯誤處理", "status": "inProgress" },
        ],
        "usage": {
            "contextTokens": 48000, "contextWindow": 200000, "contextPercent": 24,
            "rateLimits": [{ "kind": "five_hour", "percentUsed": 37, "resetsAt": "18:00" }],
            "costUsd": 1.25,
        },
        "context": {
            "total": 48000, "max": 200000, "percent": 24,
            "categories": [{ "name": "Messages", "tokens": 30000, "kind": "messages" }],
        },
        "mcpServers": [
            { "name": "cm", "status": "connected", "source": "cm", "tools": 12, "error": "" },
        ],
        "commands": [
            { "name": "compact", "description": "Compact the conversation", "route": "conversation" },
            { "name": "context", "description": "Show the context", "route": "context" },
            { "name": "mcp", "description": "Manage MCP servers", "route": "terminal" },
        ],
        "suggestion": "跑一次測試",
        "announcements": { "texts": ["週五停機維護"], "isFromOrganization": true },
        "tasks": [{
            "id": TASK, "kind": "shell", "title": "npm test", "detail": "", "command": "npm test",
            "state": "running", "isBackground": true, "startedAt": AT, "stepCount": 0,
            "summary": "", "result": "PASS src/login.test.ts", "resultTotal": 9000,
            "isHandedBack": false, "isStopping": false,
        }],
        "modes": {
            "isFast": false, "isSwitchingFast": false, "outputStyle": "Explanatory",
            "outputStyles": ["Default", "Explanatory", "Learning"],
            "isStyleListComplete": true, "isStyleLocked": false, "isSwitchingStyle": false,
        },
        "ultracode": { "isOn": false, "isSwitching": false },
        "engine": { "engine": "cli", "isSwitching": false },
        "cards": [{ "card": "request-7", "input": { "old_string": "a", "new_string": "b" } }],
        "outcomes": [{ "key": "k-fast", "result": "done" }],
        "streamChars": 120,
        "isClearing": false,
        "isCut": false,
    })
}

/// What the fake computer answers a method a conversation gained with.
pub fn answer(method: Method) -> ApiResponse {
    let done = || from_json(json!({}));
    match method {
        Method::ToolDetail => ApiResponse::ToolDetail(from_json(json!({
            "input": { "command": "npm test" },
            "detail": { "kind": "bash", "stdout": "PASS", "stderr": "" },
            "isDetailCut": false,
            "output": "PASS src/login.test.ts",
            "outputTotal": 22,
        }))),
        Method::ChatPanel => ApiResponse::ChatPanel(from_json(panel_json())),
        Method::RefreshPanel => ApiResponse::RefreshPanel(done()),
        Method::ChatSetting => ApiResponse::ChatSetting(done()),
        Method::StopChatTask => ApiResponse::StopChatTask(done()),
        Method::TaskOutput => ApiResponse::TaskOutput(from_json(json!({
            "output": "PASS src/login.test.ts", "total": 22, "isRunning": true,
        }))),
        Method::ChatFiles => ApiResponse::ChatFiles(from_json(json!({
            "files": ["src/main.rs", "src/map.rs"],
        }))),
        Method::BranchChat => ApiResponse::BranchChat(from_json(json!({
            "chat": { "instance": INSTANCE, "session": "55555555-2222-4333-8444-555555555555" },
            "mode": "default",
            "draft": { "text": "把錯誤訊息改短", "isCut": false, "images": [] },
        }))),
        Method::EndChat => ApiResponse::EndChat(done()),
        Method::ListWorktrees => ApiResponse::ListWorktrees(from_json(json!({
            "worktrees": [{
                "id": WORKTREE, "name": "login-errors", "branch": "worktree-login-errors",
                "conversations": 1, "isInUse": false, "changedAt": AT,
            }],
            "isPartial": false,
        }))),
        Method::WorktreeStatus => ApiResponse::WorktreeStatus(from_json(json!({
            "id": WORKTREE, "name": "login-errors", "branch": "worktree-login-errors",
            "changedFiles": 2, "added": 14, "removed": 3, "ahead": 1, "merge": "unmerged",
            "isInUse": false,
        }))),
        Method::RemoveWorktree => {
            ApiResponse::RemoveWorktree(from_json(json!({ "outcome": "removed" })))
        }
        other => panic!("{other:?} is not a conversation's second-version method"),
    }
}
