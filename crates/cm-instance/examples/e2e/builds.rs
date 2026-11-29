//! Where builds run (docs/host-builds.md): the guard and the command slice that every boot
//! puts in place (never among Claude Code's managed settings), the guard's answer in a shared
//! folder and outside one, the slice's limits, and a change of choice while Linux runs.

use std::path::Path;
use std::time::Duration;

use cm_instance::{FolderIdentity, InstanceRuntime, Project};
use cm_model::BuildPlace;

use crate::env::Env;
use crate::guest;

const GUARD: &str = "/usr/bin/python3 -IS /usr/local/libexec/cm/build-guard bash";

/// The guard's answer to a Bash command `command` run in `cwd`.
async fn ask_guard(runtime: &InstanceRuntime, command: &str, cwd: &str) -> anyhow::Result<String> {
    let request = serde_json::json!({
        "tool_name": "Bash",
        "tool_input": { "command": command },
        "cwd": cwd,
        "session_id": "e2e",
    });
    let script = format!(
        "printf '%s' {} | {GUARD}",
        cm_guest::quote(&request.to_string())
    );
    Ok(guest::sh(runtime, &script).await?.stdout)
}

fn project(path: &Path) -> anyhow::Result<Project> {
    Ok(Project {
        path: path.canonicalize()?,
        read_only: false,
        identity: FolderIdentity::of(path)?,
    })
}

pub async fn builds(env: &mut Env, runtime: &InstanceRuntime) -> anyhow::Result<()> {
    let installed = guest::sh(
        runtime,
        "cat /etc/cm/builds.json; \
         test -x /usr/local/libexec/cm/build-guard && echo guard; \
         test -x /usr/local/libexec/cm/claude-shell && echo shell; \
         test -e /etc/claude-code/managed-settings.d/40-claude-manager-builds.json || echo unmanaged; \
         grep -E 'MemoryMax|CPUQuota' /etc/systemd/user/cm-commands.slice",
    )
    .await?;
    let text = installed.stdout;
    env.report.check(
        "every boot puts the build guard and the command slice in place, outside managed settings",
        text.contains("\"place\": \"host\"")
            && text.contains("guard\nshell\nunmanaged\n")
            && text.contains("MemoryMax=75%"),
        text.replace('\n', " · "),
    );

    let folder = env.path(&format!("shares/builds {}", std::process::id()));
    std::fs::create_dir_all(&folder)?;
    runtime.set_projects(vec![project(&folder)?]).await?;
    let shared = folder.canonicalize()?.to_string_lossy().into_owned();
    let refused = ask_guard(runtime, "npm ci && npm test", &shared).await?;
    let light = ask_guard(runtime, "git status && ls", &shared).await?;
    let unshared = ask_guard(runtime, "cargo build", "/tmp").await?;
    env.report.check(
        "the guard turns builds in a shared folder away and lets the rest through",
        refused.contains("\"permissionDecision\": \"deny\"")
            && refused.contains("mcp__host__run")
            && light.is_empty()
            && unshared.is_empty(),
        format!(
            "shared: {} chars of refusal · light: {:?} · /tmp: {:?}",
            refused.len(),
            light,
            unshared
        ),
    );

    let slice = guest::sh(
        runtime,
        "/usr/local/libexec/cm/claude-shell 'cat /proc/self/cgroup; echo \"$((6 * 7))\"; exit 3'; echo exit=$?",
    )
    .await?;
    env.report.check(
        "Claude's commands run in the command slice, as they are",
        slice.stdout.contains("cm-commands.slice")
            && slice.stdout.contains("\n42\n")
            && slice.stdout.contains("exit=3"),
        slice.stdout.replace('\n', " · "),
    );

    runtime.set_build_place(BuildPlace::Linux);
    let mut moved = String::new();
    for _ in 0..50 {
        tokio::time::sleep(Duration::from_millis(200)).await;
        moved = guest::sh(runtime, "cat /etc/cm/builds.json").await?.stdout;
        if moved.contains("linux") {
            break;
        }
    }
    let allowed = ask_guard(runtime, "npm ci && npm test", &shared).await?;
    env.report.check(
        "a new choice reaches running Linux and the guard follows it",
        moved.contains("\"place\": \"linux\"") && allowed.is_empty(),
        format!("state {} · guard {:?}", moved.trim(), allowed),
    );
    runtime.set_build_place(BuildPlace::Host);
    runtime.set_projects(Vec::new()).await?;
    let _ = std::fs::remove_dir_all(&folder);
    Ok(())
}
