//! 協作's own views as the crew has them, with everything a phone must not see in them: each such
//! thing carries a word of its own ending in `SECRET`, and places are under [`HOME`].

use cm_proto::{CrewGoal, CrewLineup, CrewProject, CrewTask, CrewTaskDetail, CrewWorker};
use serde::de::DeserializeOwned;
use serde_json::{Value, json};

pub(crate) const HOME: &str = "/Users/someone-HOME-SECRET";
pub(crate) const AT: &str = "2026-11-21T08:00:00Z";
pub(crate) const ACCOUNT: &str = "0192f0c1-2345-7abc-8def-0123456789ab";
const FOLDER: &str = "0192f0c1-2345-7abc-8def-0123456789cd";

fn read<T: DeserializeOwned>(value: Value) -> T {
    serde_json::from_value(value).expect("as the crew has it")
}

/// Under the home folder.
fn at_home(rest: &str) -> String {
    format!("{HOME}/{rest}")
}

/// A sentence of a program's or a provider's.
fn program_said() -> String {
    format!(
        "{} said: zoe-MAIL-SECRET@example.com is not signed in, see \
         https://claude.ai/login?code=LINK-SECRET and /opt/PATH-SECRET/lib/codex",
        at_home("bin/codex")
    )
}

fn wider() -> Value {
    json!({
        "folder": FOLDER, "path": at_home("Developer"), "account": ACCOUNT, "name": "Work",
    })
}

pub(crate) fn task_json(id: &str, state: &str, next: &str) -> Value {
    let tree = at_home("app/.claude/worktrees/cm-TREE-SECRET");
    json!({
        "id": id, "goal": "o1a2b3", "project": "g1a2b3", "title": format!("Edit {tree}/a.rs"),
        "member": "m1a2b3", "memberName": "前端", "worker": {"account": ACCOUNT},
        "workerName": "Work", "state": state, "next": next,
        "activity": {"kind": "command", "text": format!("cat {tree}/a.rs"), "since": AT},
        "wait": {"reason": "folder", "tasks": [], "wider": wider()},
        "question": {
            "id": "q1", "text": format!("Keep {tree}/a.rs?"),
            "options": [at_home("b.rs")], "to": "you", "at": AT,
        },
        "stop": {"reason": "exited", "detail": program_said()},
        "summary": format!("Wrote {tree}/a.rs"),
        "dependsOn": [], "uses": [], "workspace": "own", "branch": "cm/x-t1a2b3",
        "worktree": tree, "host": "HOST-SECRET",
        "input": {"isLive": true, "canContinue": true}, "createdAt": AT, "since": AT,
    })
}

pub(crate) fn task(id: &str, state: &str, next: &str) -> CrewTask {
    read(task_json(id, state, next))
}

pub(crate) fn detail() -> CrewTaskDetail {
    read(json!({
        "task": task_json("t1a2b3", "asking", "you"),
        "spec": format!("Look in {}.", at_home("app/.claude/worktrees/cm-TREE-SECRET/src")),
        "report": format!("See {}.", at_home("notes.md")),
        "kept": program_said(),
        "files": [{"path": "src/a.rs", "added": 1, "removed": 0}],
        "history": [
            {"at": AT, "what": "stopped", "text": program_said()},
            {"at": AT, "by": "lead", "what": "messaged", "text": at_home("b.rs")},
        ],
    }))
}

pub(crate) fn goal_json(id: &str) -> Value {
    let lead = json!({"worker": {"account": ACCOUNT}, "name": "Work"});
    json!({
        "id": id, "project": "g1a2b3", "title": format!("Fix {}", at_home("app/a.rs")),
        "folder": at_home("app"), "state": "waiting",
        "waiting": {
            "reason": "folder_not_shared", "worker": lead, "detail": program_said(),
            "wider": wider(),
        },
        "lead": lead,
        "waitingMessages": [
            {"key": "k1", "text": at_home("app/a.rs"), "images": 0, "at": AT},
        ],
        "host": "HOST-SECRET", "branch": "cm/goal/o1a2b3",
        "landing": {
            "state": "blocked", "into": "main", "ahead": 1, "problem": "dirty",
            "files": [at_home("app/a.rs")],
        },
        "counts": {"needsYou": 0, "working": 0, "waiting": 1, "forLead": 0, "closed": 0},
        "createdAt": AT, "updatedAt": AT,
    })
}

pub(crate) fn goal(id: &str) -> CrewGoal {
    read(goal_json(id))
}

pub(crate) fn member_json() -> Value {
    json!({
        "id": "m1a2b3", "name": "前端", "avatar": {"kind": "icon", "icon": "code", "color": "blue"},
        "worker": {"account": ACCOUNT}, "workerName": "Work", "isLead": true, "seats": 2,
        "note": format!("Only {}", at_home("app")),
    })
}

pub(crate) fn project() -> CrewProject {
    read(json!({
        "id": "g1a2b3", "name": "Editor", "fromAccount": ACCOUNT,
        "folders": [at_home("app")], "members": [member_json()], "capacities": [],
        "askBeforeLanding": false, "createdAt": AT, "updatedAt": AT,
    }))
}

pub(crate) fn worker(state: &str) -> CrewWorker {
    read(json!({
        "worker": {"account": ACCOUNT}, "name": "Work", "kind": "account", "state": state,
        "problem": "cannot_start", "detail": program_said(), "running": [], "isLive": true,
        "desktop": {"state": "unavailable", "problem": "signed_out", "detail": program_said()},
    }))
}

pub(crate) fn lineup() -> CrewLineup {
    read(json!({
        "id": "l1a2b3", "project": "g1a2b3", "goal": "o1a2b3",
        "conversation": "CONVERSATION-SECRET", "intro": format!("See {}.", at_home("app")),
        "cards": [{
            "member": {
                "name": "後端", "worker": {"account": ACCOUNT}, "isLead": false, "seats": 2,
                "note": format!("Only {}", at_home("app")),
            },
            "reason": format!("Knows {}.", at_home("app")), "exists": false,
        }],
        "workers": [], "state": "pending", "createdAt": AT,
    }))
}
