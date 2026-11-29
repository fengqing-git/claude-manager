//! The `helpers` tool: the accounts and the agents on this computer a main account may hand
//! tasks to, and whether each can take work in the folder it is in now.

use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::Arc;

use cm_model::{InstanceId, Language};
use cm_proto::InstanceState;
use serde_json::{Value, json};

use super::Team;
use super::delegate::Caller;
use super::folders::{check_leader_writes, resolve_cwd, shared_folder};
use super::linux::LinuxCapacity;
use super::models;

impl Team {
    /// A worker that takes no new tasks for now says until when and why.
    fn add_rest(&self, entry: &mut Value, worker: &super::scheduler::plan::WorkerKey) {
        let now = jiff::Timestamp::now();
        let rest = self
            .rests
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .resting(now)
            .remove(worker);
        if let Some(rest) = rest {
            entry["restingUntil"] = json!(rest.until);
            entry["restReason"] = json!(rest.reason);
        }
    }
}

/// What `helpers` says of a window whose share Claude Code has not said yet.
pub(super) const UNREAD: &str = "not read yet: Claude Code says a window's share during a \
    task run when it changes, and in /usage for an account signed in with claude.ai while it \
    runs no task";

/// What an account has left, as its Claude Code last said: whether it takes new tasks, and
/// each window's share used and reset. Claude Manager acts on it by itself. A share not read
/// yet says so.
fn usage(standing: &super::quota::Standing) -> Value {
    let mut usage = json!({ "state": standing.state() });
    for window in [
        cm_proto::TeamQuotaWindow::FiveHour,
        cm_proto::TeamQuotaWindow::Weekly,
    ] {
        let key = match window {
            cm_proto::TeamQuotaWindow::FiveHour => "fiveHour",
            cm_proto::TeamQuotaWindow::Weekly => "weekly",
        };
        let reading = standing
            .windows
            .iter()
            .find(|reading| reading.window == window);
        let mut said = match reading {
            Some(reading) => json!({
                "usedPercent": reading.used_percent,
                "resetsAt": reading.resets_at,
                "readAt": reading.observed_at,
            }),
            None => json!({ "usedPercent": null }),
        };
        if reading.is_none_or(|reading| reading.used_percent.is_none()) {
            said["unread"] = json!(UNREAD);
        }
        usage[key] = said;
    }
    usage
}

/// What `helpers` says of an account with no limit of its own.
pub(super) const FOLLOWS_MAIN_ACCOUNT: &str = "follows the main account's limit";

pub(super) async fn helpers(team: &Arc<Team>, caller: &Caller) -> Result<Value, String> {
    let leader = caller.leader;
    let settings = team.settings(leader).await?;
    if !settings.enabled || (settings.helpers.is_empty() && settings.agents.is_empty()) {
        return Err("handing tasks to other accounts is turned off for this account".into());
    }
    let (instances, folders) = team
        .store
        .call(|store| Ok((store.list_instances()?, store.list_folders()?)))
        .await
        .map_err(|_| "Claude Manager could not read its settings".to_owned())?;
    let (cwd, checked) = (caller.cwd.clone(), folders.clone());
    let resolved = tokio::task::spawn_blocking(move || resolve_cwd(&cwd, &checked, leader).ok())
        .await
        .ok()
        .flatten();
    let folder = resolved
        .as_deref()
        .and_then(|cwd| shared_folder(cwd, &folders, leader));
    // Every running helper's Linux at once, each waiting a moment at most.
    let capacities: HashMap<InstanceId, LinuxCapacity> =
        futures::future::join_all(settings.helpers.iter().copied().filter_map(|helper| {
            team.linux.running_since(helper)?;
            Some(async move { (helper, team.linux.read_capacity(helper).await) })
        }))
        .await
        .into_iter()
        .filter_map(|(helper, capacity)| Some((helper, capacity?)))
        .collect();
    let mut listed = Vec::new();
    for helper in &settings.helpers {
        let Some(instance) = instances.iter().find(|instance| instance.id == *helper) else {
            continue;
        };
        let name = instance.name.as_str();
        let (is_shared, is_writable) = folder.map_or((false, false), |folder| {
            (folder.instances.contains(helper), folder.can_write(*helper))
        });
        // An account the user set a number for counts its own sub-sessions and tasks too; one
        // on automatic has no limit of its own and takes what this account's limit allows.
        let (active, concurrency) = match super::limits::per_helper(instance.task_limit) {
            super::limits::Limit::Total(limit) => (
                team.board().load(*helper, team.sub_sessions.count(*helper)),
                json!(limit),
            ),
            super::limits::Limit::Role(_) | super::limits::Limit::Open => (
                team.board().active_helped_by(*helper),
                json!(FOLLOWS_MAIN_ACCOUNT),
            ),
        };
        let mut entry = json!({
            "type": "account",
            "account": name,
            "command": instance.slot.command(),
            "state": state_name(&team.linux.state(*helper)),
            "folderShared": is_shared,
            "writable": is_writable,
            "activeJobs": active,
            "concurrency": concurrency,
        });
        // Its first task here gives it the folder to change (`share`).
        if folder.is_some() && !is_writable {
            entry["sharedWhenTaskStarts"] = json!(true);
        }
        team.add_rest(
            &mut entry,
            &super::scheduler::plan::WorkerKey::Account(*helper),
        );
        entry["usage"] = usage(&team.standing(*helper));
        if let Some((window, until)) = team.standing(*helper).limited {
            entry["restingUntil"] = json!(until);
            entry["restReason"] = json!(cm_proto::TeamRestReason::Quota);
            entry["restWindow"] = json!(window);
        }
        // The hold below goes by the same reading.
        let capacity = capacities.get(helper).copied();
        if let Some(capacity) = &capacity {
            entry["linux"] = linux(capacity);
        }
        if let Some(reason) = team.account_hold(*helper) {
            held(
                &mut entry,
                reason,
                team.linux.mcp_connections(*helper),
                capacity,
            );
        }
        let known = team.account_models(*helper).await;
        if let Some((models, _)) = &known {
            entry["models"] = models::listed(models);
        }
        // Its Linux is asked in a folder shared with it; the answer is there next time.
        if let Some(shared) = folders
            .iter()
            .find(|folder| folder.instances.contains(helper))
        {
            let read_at = known.map(|(_, read_at)| read_at);
            team.refresh_account_models(*helper, PathBuf::from(&shared.folder.path), read_at);
        }
        listed.push(entry);
    }
    // An agent works in this computer's copy of the same folder; git in this account's
    // Linux makes its worktree, so this account must be able to change the folder.
    let is_writable = folder.is_some_and(|folder| check_leader_writes(folder, leader).is_ok());
    let agents = team.listed_agents(leader).await;
    let offered = futures::future::join_all(
        agents
            .iter()
            .map(|(agent, _)| team.models_of(agent.kind, &agent.program, false)),
    )
    .await;
    for ((agent, problem), offered) in agents.into_iter().zip(offered) {
        let mut entry = json!({
            "type": "agent",
            "agent": agent.name,
            "kind": agent.what(),
            "available": problem.as_ref().is_none_or(|problem| !problem.is_blocking()),
            "writable": is_writable,
            "activeJobs": team.board().active_for_agent(&agent.id),
            "concurrency": agent.concurrency,
        });
        team.add_rest(
            &mut entry,
            &super::scheduler::plan::WorkerKey::Agent(agent.id.clone()),
        );
        if let Some(version) = &agent.version {
            entry["version"] = json!(version);
        }
        if let Some(model) = team.default_model(&agent) {
            entry["defaultModel"] = json!(model);
        }
        if let Some(effort) = &agent.effort {
            entry["defaultEffort"] = json!(effort);
        }
        match offered {
            Ok(offered) => entry["models"] = models::listed(&offered),
            Err(why) => entry["modelsProblem"] = json!(why.text(Language::En)),
        }
        if let Some(problem) = &problem {
            entry["problem"] = json!(problem.text(Language::En));
        }
        listed.push(entry);
    }
    Ok(json!({"helpers": listed}))
}

const MIB: u64 = 1 << 20;

/// What an account's running Linux has left, in MiB: `memoryAvailable` counts the cache Linux
/// gives up at once.
fn linux(capacity: &LinuxCapacity) -> Value {
    json!({
        "memoryAvailableMiB": capacity.memory_available / MIB,
        "memoryTotalMiB": capacity.memory_total / MIB,
        "cores": capacity.cpus,
        "sessions": capacity.sessions,
    })
}

/// An account that takes no run for now (`scheduler/health.rs`) says why, with no end: a
/// sign-in that ended says more than a usage limit, which says more than too little memory or
/// full connections.
fn held(
    entry: &mut Value,
    reason: cm_proto::TeamRestReason,
    open: usize,
    capacity: Option<LinuxCapacity>,
) {
    let is_quota = entry["restReason"] == json!(cm_proto::TeamRestReason::Quota);
    let problem = match reason {
        cm_proto::TeamRestReason::SignInEnded => SIGN_IN_ENDED.to_owned(),
        cm_proto::TeamRestReason::MemoryLow if !is_quota => {
            let left = capacity.map_or_else(String::new, |capacity| {
                format!(
                    " ({} MiB of {} MiB available, {} sessions open)",
                    capacity.memory_available / MIB,
                    capacity.memory_total / MIB,
                    capacity.sessions
                )
            });
            format!(
                "its Linux has too little memory left for another Claude Code session{left}; it \
                 takes no new task, one handed to it by delegate included, until some frees up \
                 as its sessions end, and its tasks wait meanwhile. The user can raise its \
                 memory in Claude Manager (the account's settings › Sandbox › Resources › \
                 Memory limit), from its next start"
            )
        }
        cm_proto::TeamRestReason::ConnectionsFull if !is_quota => {
            entry["mcpConnections"] = json!({
                "open": open,
                "limit": crate::mcp::limits::MAX_CONNECTIONS,
            });
            format!(
                "its conversations hold {open} of the {} MCP connections an account may have \
                 open, too many for another session to get its tools; it takes no new task, \
                 one handed to it by delegate included, until some close, and its tasks wait \
                 meanwhile",
                crate::mcp::limits::MAX_CONNECTIONS
            )
        }
        _ => return,
    };
    if let Some(fields) = entry.as_object_mut() {
        fields.remove("restingUntil");
        fields.remove("restWindow");
    }
    entry["restReason"] = json!(reason);
    entry["problem"] = json!(problem);
}

/// What `helpers` says of an account whose Claude Code was signed out.
pub(super) const SIGN_IN_ENDED: &str = "its Claude Code is signed out: its sign-in ended and \
    could not be renewed. It takes no task, one handed to it by delegate included, until the \
    user signs in again in its terminal (/login); its tasks wait meanwhile and start by \
    themselves after";

fn state_name(state: &InstanceState) -> &'static str {
    match state {
        InstanceState::Stopped => "stopped",
        InstanceState::Starting { .. } => "starting",
        InstanceState::Running => "running",
        InstanceState::Stopping => "stopping",
        InstanceState::Failed { .. } => "failed",
        InstanceState::Deleting => "deleting",
    }
}
