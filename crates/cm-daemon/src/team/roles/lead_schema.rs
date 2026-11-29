//! What 監工's Claude Code reads about its `team` tools: the old tools' recipe, told for roles
//! and members (`docs/role-teams.md`〈MCP 工具〉). Claude Code shows each description whole
//! only up to 2,048 characters, so each stays below that.

use cm_proto::{
    MAX_DEPENDENCIES, MAX_ESTIMATE_MINUTES, MAX_MATRIX_CELLS, MAX_MILESTONE_CHARS, MAX_NEW_TASKS,
    MAX_NO_CONFLICT, MAX_TASK_CHECKS, MAX_WORK_AREAS, WorkKind,
};
use serde_json::{Map, Value, json};

use crate::team::limits;
use crate::team::matrix::MAX_LEAD_SETS_PER_HOUR;
use crate::team::tools::schema::{UNTRUSTED, criteria, depends_on, job, priority};
use crate::teams::convert::word;

/// The lead's tools, by name.
pub(super) const NAMES: [&str; 24] = [
    "roles",
    "checks",
    "set_matrix",
    "create_tasks",
    "delegate",
    "list_tasks",
    "get_task",
    "history",
    "update_task",
    "move_task",
    "accept",
    "send_back",
    "retry",
    "answer",
    "reassign",
    "cancel",
    "factory",
    "wait",
    "pause",
    "resume",
    "reply",
    crate::team::notify::leader::NAME,
    "memory_read",
    "memory_write",
];

const MAX_ACCEPTED: usize = 64;

/// How the goal's conversation hears of its tasks.
const NOTIFIED: &str = "Each task reports to this conversation: when it finishes, fails or \
    pauses, or its member writes to you, Claude Manager tells this conversation in a message \
    that starts with [Collaboration update], as soon as it is free. What a member writes to you \
    also comes with the answer to your next team call, in helperMessages with when it was sent, \
    and what the user tells a member in userMessages (the user's own words: they may change \
    the task). Do not poll for that.";

const REVIEWING: &str = "A finished task waits in review: check it and its criteria, then \
    accept it (Claude Manager merges it into the goal's integration branch; never merge it into \
    the work folder yourself) or send_back concrete feedback. Never redo a task you handed out; \
    only do_it_yourself work is yours to do.";

/// What each entry of `create_tasks`' answer says (`docs/team-dispatch.md`〈工具〉).
const OUTCOMES: &str = "Each entry of jobs answers the task at its place: placed or borrowed \
    (queued, with why); do_it_yourself (nothing queued: small, low-risk work no member can \
    take: do it yourself, once the tasks in after are accepted); needs_owner (queued, waiting \
    for the user: tell the user in one sentence what ask says; do not hand it out again or \
    poll). Name tasks to the user by their title, never by number.";

const STATES: &str = "States: queued (waits for a member of its role), starting, working, \
    pausing, paused, review (finished, waits for your review), changes_requested (sent back, \
    waits for its member), waiting_answer (its member asked a question and stopped; see \
    question), done (accepted), failed, cancelled.";

const RECIPE: &str = "Splitting: cut a big project into milestones (give each task its \
    milestone), and each into tasks one member can finish and verify alone within an hour or \
    two. Give every task its kind, size and risk, platform when it must work on one \
    (linux_and_mac: on both), areas when it changes code (overlapping areas run one after \
    another; no_conflict_with only when sure they never meet), checks by id from the checks \
    tool, and estimate_minutes when it is small; leave role out unless the user names one. In \
    task, write what a new colleague needs: goal, files, constraints, how to verify; in \
    criteria, what you will check. Use depends_on for order (it waits until the other is \
    merged). Operations tasks (build, deploy, release) need no approval: the user decided so. \
    Priority high: others wait on it; urgent: the user needs it now. Refused for the user's \
    task limit: ask the user, never get around it.";

/// What a task's news is, in `create_tasks`, which has no room for all of [`NOTIFIED`].
const NOTIFIED_SHORT: &str = "News of each task comes into this conversation as \
    [Collaboration update]: do not poll.";

const CHOOSING: &str = "Pick the model and effort by how hard the task is, from the ones \
    roles lists for that member: trivial edits or lookups: low; routine features and tests: \
    medium; changes across many files or debugging: high; hard design or long autonomous \
    work: xhigh or max. A member the user set a model or effort for in the role always runs on \
    that, whatever the task names; the rest take the task's, else the role's default. Higher \
    effort and stronger models use more of that member's usage.";

fn role() -> Value {
    json!({"type": "string", "description": "The role it goes to: its id or name, from roles (not the lead's own)."})
}

fn risk() -> Value {
    json!({"type": "string", "enum": ["low", "medium", "high"], "description": "low: a slip is cheap to undo; medium: it needs care; high: risky (security, payments, data, migrations), and you are woken to review it as soon as it is ready."})
}

/// The description fields of a task (`TeamWork`), into `properties`.
fn add_work(properties: &mut Map<String, Value>) {
    let kinds: Vec<String> = WorkKind::ALL.iter().map(word).collect();
    for (name, property) in [
        (
            "kind",
            json!({"type": "string", "enum": kinds, "description": "What kind of work it is: Claude Manager routes it to the role covering this kind and the member best at it."}),
        ),
        (
            "size",
            json!({"type": "string", "enum": ["small", "medium", "large"], "description": "small: about 30 minutes or less; medium (default): 30 to 120 minutes; large: more (split it instead)."}),
        ),
        (
            "platform",
            json!({"type": "string", "enum": ["any", "linux", "mac", "windows", "linux_and_mac"], "description": "Where the result must work; defaults to any. Claude Manager gives it to a member who can build and test there. linux_and_mac: written once, it must work on both; give the goal a matrix (set_matrix) with cells on both so the end result is checked there."}),
        ),
        (
            "areas",
            json!({"type": "array", "items": {"type": "string"}, "maxItems": MAX_WORK_AREAS, "description": "Folders or files it will change, relative to the repository, such as src/codec. Give them for code."}),
        ),
        (
            "engine",
            json!({"type": "string", "enum": ["claude", "codex", "gemini", "antigravity", "other"], "description": "Only when the user insists on one AI: only members running it may take it."}),
        ),
        (
            "checks",
            json!({"type": "array", "items": {"type": "string"}, "maxItems": MAX_TASK_CHECKS, "description": "Ids from the project's list of checks (the checks tool) to run after each report instead of those marked task. Never a command."}),
        ),
        (
            "estimate_minutes",
            json!({"type": "integer", "minimum": 1, "maximum": MAX_ESTIMATE_MINUTES, "description": "How long one member should take."}),
        ),
        (
            "no_conflict_with",
            json!({"type": "array", "items": {"type": "string"}, "maxItems": MAX_NO_CONFLICT, "description": "Tasks of this repository (ids, or #2 for a task of this call) whose areas overlap this one's but whose changes you are sure never meet: they may run at the same time. Leave it out when unsure; overlapping tasks then run one after another."}),
        ),
        (
            "milestone",
            json!({"type": "string", "maxLength": MAX_MILESTONE_CHARS, "description": "The milestone it belongs to, one short line; the plan groups the goal's tasks by it."}),
        ),
    ] {
        properties.insert(name.to_owned(), property);
    }
}

fn with_work(mut schema: Value) -> Value {
    if let Some(Value::Object(properties)) = schema.get_mut("properties") {
        add_work(properties);
    }
    schema
}

fn eligibility() -> Value {
    let names = |what: &str| json!({"type": "array", "items": {"type": "string"}, "maxItems": MAX_DEPENDENCIES, "description": what});
    json!({
        "type": "object",
        "description": "Who in the role may do it: a member fits when it is named here or its kind is listed. Leave it out for anyone in the role.",
        "properties": {
            "accounts": names("Account members, by name."),
            "agents": names("Agent members, by name."),
            "kinds": {
                "type": "array",
                "items": {"type": "string", "enum": ["account", "codex", "claude_code", "gemini", "antigravity", "custom", "cli"]},
                "description": "account: any account member; cli: any catalog agent CLI; the rest: agents of that kind.",
            },
        },
        "additionalProperties": false,
    })
}

fn new_task() -> Value {
    with_work(json!({
        "type": "object",
        "properties": {
            "title": {"type": "string", "description": "A short title for the task card, one line."},
            "role": {"type": "string", "description": "Usually leave it out and give kind; name a role (its id or name, from roles, not the lead's own) only when the user asks for that role."},
            "task": {"type": "string", "description": "Everything the member needs: goal, files, constraints, how to verify. At most 32 KiB."},
            "criteria": criteria(),
            "priority": priority(),
            "risk": risk(),
            "eligibility": eligibility(),
            "depends_on": depends_on(", or #2 for the second task of this call"),
            "base": {"type": "string", "description": "The commit, branch or tag to start from (another task's branch, say), read when it starts; defaults to HEAD."},
            "model": {"type": "string", "description": "A model id from roles; give it only when every member it may go to offers it. A member with its own model in the role (roles: model) runs on that instead. Leave it out for the role's default."},
            "effort": {"type": "string", "description": "An effort that model takes; leave it out for the default."},
        },
        "required": ["title", "task"],
        "additionalProperties": false,
    }))
}

fn job_only() -> Value {
    json!({"type": "object", "properties": {"job": job()}, "required": ["job"], "additionalProperties": false})
}

pub(super) fn definitions() -> Value {
    json!([
        {
            "name": "roles",
            "description": "Lists the team's roles (every role but yours, the lead) and how the team dispatches (dispatch: cost preference, whether a role may lend a free member to work no role covers, and how big work you may do yourself): each role's id, name, what it does (duty), the kinds of work it covers (kinds, main first), its default model and effort if set, and its members in the order work passes between them. Each member: name, type (account, or agent with its kind), state (available, working, nearly_full: takes nothing new, five_hour_limit, weekly_limit, resting, signed_out, held: paused by the user, unavailable), until when and why (until, problem), usage (fiveHour and weekly usedPercent and resetsAt), how many of this role's tasks it takes at once (concurrency) and runs now (running), the model and effort the user set for it in this role (model, effort: its runs always use them, even when a task names another, so a task's model only reaches members that set none), and the models it offers (models: id, label, efforts, defaultEffort, isDefault; an agent also gives defaultModel, defaultEffort). canTakeNow says whether a member could start one of the role's tasks now; if not, nextFree and nextFreeAt say who is back first, and when. factory says whether waiting tasks start; only the user switches it. Claude Manager picks the member and moves work by itself: a 5-hour limit waits for its reset (unless the team says to switch), and a weekly limit, an ended sign-in or repeated failed runs hand the task to the next member, who goes on in the same worktree and branch. Each member also has its profile (engine, class, strengths: the kinds it is good at, cost, platforms) for the model it runs in this role, its record with that model (record: per kind with 3 tasks or more, firstPassPercent accepted at the first review, and tasks), and quota (leftPercent and its basis). Claude Manager picks the member by kind and ability: you need not name Codex for algorithms. Use this to see who can take what, not to move tasks around quotas.",
            "inputSchema": {"type": "object", "properties": {}, "additionalProperties": false},
        },
        {
            "name": "checks",
            "description": "Read-only: each project's list of checks, as the user set them in Claude Manager: id, name, when it runs by itself (task: after each report of a task that names none; merge: on the goal's integration branch after each merge; final: once every task of the goal is merged), platform (linux, mac, windows: where it must run) and its command. Also this goal's acceptance matrix (matrix: its cells, and each cell's latest result with isCurrent: of the branch as it is now) and the platforms a matrix may name (platforms). Name checks by id per platform; only the user adds checks or changes their commands, in Claude Manager.",
            "inputSchema": {"type": "object", "properties": {}, "additionalProperties": false},
        },
        {
            "name": "set_matrix",
            "description": format!("Sets this goal's acceptance matrix: which checks of the project's list (ids from the checks tool) must pass on which platform before the goal is done. Once every task of the goal is merged into its integration branch, Claude Manager runs every cell, Linux cells in Linux and mac or windows cells on the user's computer, and the project's own final checks as well: you can add checks, never take the user's away. Each platform that fails gets a debugging task of its own for that platform, and you hear what failed where. Use it when the goal's result must work on more than one platform, or on the user's computer; give its tasks their platform too. Only ids of the list and platforms from the checks tool's platforms; never a command. cells replaces the whole matrix (an empty list removes it), but the cells the user set stay: keep every one of them in cells (the checks tool's matrix shows setBy per cell); you may add to them and replace or remove your own, and a list that leaves one out is refused (owner_cells). At most {MAX_MATRIX_CELLS} cells and {MAX_LEAD_SETS_PER_HOUR} changes an hour. A refusal says why (reason) and which cell (index, from 0)."),
            "inputSchema": {
                "type": "object",
                "properties": {
                    "cells": {
                        "type": "array",
                        "maxItems": MAX_MATRIX_CELLS,
                        "items": {
                            "type": "object",
                            "properties": {
                                "platform": {"type": "string", "enum": ["linux", "mac", "windows"], "description": "Where it must pass."},
                                "check": {"type": "string", "description": "A check id from the checks tool, never a command."},
                            },
                            "required": ["platform", "check"],
                            "additionalProperties": false,
                        },
                    },
                },
                "required": ["cells"],
                "additionalProperties": false,
            },
        },
        {
            "name": "create_tasks",
            "description": format!("Adds tasks for the team, up to {MAX_NEW_TASKS} a call; hundreds may wait. Claude Manager routes each to the role covering its kind (or the role it names) and starts it when a member has room, by priority, then oldest first: do not wait for one task before adding the next. Each works unattended in its own git worktree and branch, from HEAD when it starts (commit what it needs first). {RECIPE} {OUTCOMES} {NOTIFIED_SHORT} {REVIEWING}"),
            "inputSchema": {
                "type": "object",
                "properties": {
                    "tasks": {"type": "array", "items": new_task(), "minItems": 1, "maxItems": MAX_NEW_TASKS},
                    "folder": {"type": "string", "description": "The repository to work in, inside one of the team's project folders; defaults to the team's first folder."},
                },
                "required": ["tasks"],
                "additionalProperties": false,
            },
        },
        {
            "name": "delegate",
            "description": format!("Creates one task for a named member of a role and starts it as soon as that member has room in the role; otherwise it waits. Give the role and exactly one of account or agent. Prefer create_tasks for several tasks or to let Claude Manager pick the member. It works unattended in its own git worktree and branch of the team's repository, starting from HEAD (uncommitted changes are not included), commits there, and reports back. Returns at once with the task id. {NOTIFIED} {REVIEWING} {CHOOSING}"),
            "inputSchema": with_work(json!({
                "type": "object",
                "properties": {
                    "role": role(),
                    "account": {"type": "string", "description": "An account member of the role, by name. Leave it out when you name an agent."},
                    "agent": {"type": "string", "description": "An agent member of the role, by name. Leave it out when you name an account."},
                    "task": {"type": "string", "description": "Everything the member needs: goal, files, constraints, how to verify. At most 32 KiB."},
                    "title": {"type": "string", "description": "A short title for the task card."},
                    "criteria": criteria(),
                    "priority": priority(),
                    "risk": risk(),
                    "depends_on": depends_on(""),
                    "model": {"type": "string", "description": "One of that member's model ids from roles. If the user set the member's own model or effort in the role (roles: model, effort), that wins over this. Leave it out for the role's default, or its own."},
                    "effort": {"type": "string", "description": "One of the efforts that model takes. Leave it out for the default."},
                    "base": {"type": "string", "description": "Optional commit or branch to start from; defaults to HEAD."},
                },
                "required": ["role", "task", "title"],
                "additionalProperties": false,
            })),
        },
        {
            "name": "list_tasks",
            "description": format!("Lists the team's tasks in short rows: id, title, role, state, priority, member, progress (done/total of its checklist), how often it changed members (handovers), and why a waiting one has not started. Tasks that need you come first (review, failed, paused), then running ones, then the queue in the order it starts, then finished ones, newest first. {STATES} Use get_task or history for one task."),
            "inputSchema": {
                "type": "object",
                "properties": {
                    "states": {"type": "array", "items": {"type": "string", "enum": ["queued", "starting", "working", "pausing", "paused", "review", "changes_requested", "waiting_answer", "done", "failed", "cancelled"]}, "description": "Only these states."},
                    "priority": priority(),
                    "role": {"type": "string", "description": "Only tasks of this role, by id or name."},
                    "worker": {"type": "string", "description": "Only tasks of this member, by name."},
                    "limit": {"type": "integer", "minimum": 1, "maximum": 200, "description": "At most this many rows; defaults to 50."},
                },
                "additionalProperties": false,
            },
        },
        {
            "name": "get_task",
            "description": format!("Shows one task: its task text and criteria, role and member, state, priority, dependencies, progress, handovers, branch and worktree, why it waits, and once it ran, the member's latest report with the branch's diff stat, commits and files left uncommitted. {UNTRUSTED}"),
            "inputSchema": job_only(),
        },
        {
            "name": "history",
            "description": format!("Shows everything that happened to a task, oldest first: its creation, each run of a member (what started it, its commits and report), each review (accepted or sent back, with the feedback) and each change of member. Reports of earlier runs are shortened. Read it before you send a task back again. {UNTRUSTED}"),
            "inputSchema": job_only(),
        },
        {
            "name": "update_task",
            "description": "Changes a task; only what you give changes. Title, priority, dependencies, role and what the work is (kind, size, platform, areas, engine, checks, estimate_minutes; an empty list clears areas or checks) while it waits: a new kind or engine routes a task that never started again; its task text, criteria and eligibility only until it first starts. A task the user placed by hand keeps its role, eligibility and description. Use move_task to change its place in the queue, reassign to give it to another member of its role, and cancel to drop it.",
            "inputSchema": with_work(json!({
                "type": "object",
                "properties": {
                    "job": job(),
                    "title": {"type": "string"},
                    "role": {"type": "string", "description": "Another role, by id or name; it must have members."},
                    "task": {"type": "string", "description": "At most 32 KiB."},
                    "criteria": {"type": "string", "description": "At most 16 KiB; empty removes them."},
                    "priority": priority(),
                    "risk": risk(),
                    "eligibility": eligibility(),
                    "depends_on": depends_on("; an empty list removes them"),
                },
                "required": ["job"],
                "additionalProperties": false,
            })),
        },
        {
            "name": "move_task",
            "description": "Moves a waiting task (queued or changes_requested) in the queue: just before another waiting task, or last of its priority; with priority, into that priority. Tasks start by priority, then in this order.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "job": job(),
                    "before": {"type": "string", "description": "The waiting task it goes just before."},
                    "priority": priority(),
                },
                "required": ["job"],
                "additionalProperties": false,
            },
        },
        {
            "name": "accept",
            "description": format!("Accepts a task in review (or a failed, paused or sent-back one) once you checked it and its criteria. Claude Manager then merges it into the goal's integration branch; tasks that depend on it start once it is merged. Its branch and worktree stay until the user cleans them up. Give job for one task, or jobs for up to {MAX_ACCEPTED} you reviewed: each is accepted on its own, and results says for each whether it was, or why not, so one that cannot be accepted holds back none of the others."),
            "inputSchema": {
                "type": "object",
                "properties": {
                    "job": job(),
                    "jobs": {"type": "array", "items": {"type": "string"}, "minItems": 1, "maxItems": MAX_ACCEPTED, "description": "Several task ids to accept at once, instead of job."},
                    "note": {"type": "string", "description": "Optional: what you checked, at most 16 KiB; with jobs, it goes with each."},
                },
                "additionalProperties": false,
            },
        },
        {
            "name": "send_back",
            "description": "Sends a task in review (or a done, failed or paused one) back to its member with your feedback. It continues in the same conversation and branch, so the member keeps what it learned, ahead of new tasks of its priority, and returns to review. Make the feedback concrete: what is wrong, the exact commands that failed with their output quoted, and what done looks like. Do not fix it yourself. Every round stays in history.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "job": job(),
                    "feedback": {"type": "string", "description": "At most 16 KiB."},
                },
                "required": ["job", "feedback"],
                "additionalProperties": false,
            },
        },
        {
            "name": "retry",
            "description": "Tries a failed or paused task again once what stopped it is fixed or has passed (its member signed in again, the folder is shared, a passing error): it goes on in the same conversation and branch, told why the last run stopped, ahead of new tasks of its priority. It needs no feedback and uses no review round; to ask for changes to a report, use send_back. Claude Manager already tries passing failures again, and hands repeated ones to the next member, by itself, so read why it stopped (get_task) first. At most twice in a row for a task until a run reports: after that, tell the user what stops it.",
            "inputSchema": job_only(),
        },
        {
            "name": "answer",
            "description": "Answers the question a member asked you (a task in waiting_answer whose question is to main; it also came as a [Collaboration update]). The member goes on in the same conversation with your answer, ahead of new tasks of its priority. Answer from what you know; when only the user can decide, ask the user first. Questions to the user are theirs to answer in Claude Manager: do not answer those, and do not wait for them either.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "job": job(),
                    "answer": {"type": "string", "description": "At most 16 KiB; to pick an option, give its text."},
                },
                "required": ["job", "answer"],
                "additionalProperties": false,
            },
        },
        {
            "name": "reassign",
            "description": "Lets a waiting, paused or failed task go on with another member of its role than the one on it (not one the user placed by hand): the member you name (to), or anyone eligibility allows within the role. It goes on in the same worktree and branch, from one account to another in the same conversation; otherwise with a handover brief and the task's handoff pack. Usage limits, ended sign-ins and repeated failures need no reassign: Claude Manager hands work over by itself. Naming the member it has brings back to it a task that left it. To give it to another role, use update_task.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "job": job(),
                    "to": {"type": "string", "description": "The member of its role to take it next, by name, from roles."},
                    "eligibility": eligibility(),
                },
                "required": ["job"],
                "additionalProperties": false,
            },
        },
        {
            "name": "cancel",
            "description": "Ends a task for good, waiting or running. Its branch and conversation stay. Tasks that depend on it do not start until you change their dependencies.",
            "inputSchema": job_only(),
        },
        {
            "name": "factory",
            "description": format!("Shows whether the team's factory runs (running: queued tasks start by themselves; paused: none start, running ones go on) with how many of the team's tasks are in each state and the next ones to start. Only the user switches it, in Claude Manager. {STATES}"),
            "inputSchema": {"type": "object", "properties": {}, "additionalProperties": false},
        },
        {
            "name": "wait",
            "description": format!("Blocks until one of the tasks needs you (review, paused, failed, done or cancelled), one of their members sends you a message, the user tells one of their members something, or wait_ms passes (at most 50000), and returns where each stands, with the members' messages for you (helperMessages) and what the user told them (userMessages). Tasks in review include the report, the branch's diff stat, its commits and files left uncommitted. You do not need it to learn when a task ends: {NOTIFIED} Use it when you truly need to block. {UNTRUSTED}"),
            "inputSchema": {
                "type": "object",
                "properties": {
                    "jobs": {"type": "array", "items": {"type": "string"}, "maxItems": 64, "description": "Task ids; defaults to the running tasks this conversation handed out."},
                    "wait_ms": {"type": "integer", "minimum": 0, "maximum": limits::MAX_WAIT_MS},
                },
                "additionalProperties": false,
            },
        },
        {
            "name": "pause",
            "description": "Pauses a running task when its current step ends (at most 60 seconds later). Its branch, worktree and conversation stay; resume continues it.",
            "inputSchema": job_only(),
        },
        {
            "name": "resume",
            "description": "Continues a paused task in the same conversation and branch, with new instructions if you give a message.",
            "inputSchema": {
                "type": "object",
                "properties": {"job": job(), "message": {"type": "string"}},
                "required": ["job"],
                "additionalProperties": false,
            },
        },
        {
            "name": "reply",
            "description": "Asks a task in review, failed or paused a follow-up question, in the same conversation and branch. To ask for changes after reviewing it, use send_back, which records the round.",
            "inputSchema": {
                "type": "object",
                "properties": {"job": job(), "message": {"type": "string"}},
                "required": ["job", "message"],
                "additionalProperties": false,
            },
        },
        message_task(),
        {
            "name": "memory_read",
            "description": "Reads the team memory, which every member gets with each task (conventions, how to build, test and deploy, pitfalls, the user's decisions and preferences), with its revision. Read it before you write it.",
            "inputSchema": {"type": "object", "properties": {}, "additionalProperties": false},
        },
        {
            "name": "memory_write",
            "description": "Writes the team memory, which every member gets with each task. Keep it short and current: what each task should know and would not find in the repository (conventions, how to build, test and deploy, pitfalls, the user's decisions and preferences). Never secrets: a line that looks like a key, token or password is refused, and so is more than 32 KiB. Give the revision memory_read gave you: if the user or another goal's lead changed it since, nothing is written and you read it again. mode replace (the default) sets the whole text; append adds text at the end, on new lines.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "text": {"type": "string", "description": "Markdown."},
                    "revision": {"type": "integer", "minimum": 0, "description": "The revision you read."},
                    "mode": {"type": "string", "enum": ["replace", "append"]},
                },
                "required": ["text", "revision"],
                "additionalProperties": false,
            },
        },
    ])
}

/// `message_task`, told of members.
fn message_task() -> Value {
    let mut tool = crate::team::notify::leader::definition();
    if let Some(Value::String(description)) = tool.get_mut("description") {
        *description = description
            .replace("tasks' helpers", "tasks' members")
            .replace("helper", "member");
    }
    tool
}
