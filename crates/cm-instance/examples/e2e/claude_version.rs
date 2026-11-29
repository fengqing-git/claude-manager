//! The Claude Code release an account is held to, on a fresh account (`claude-version`): the
//! first setup installs exactly the pinned release with Claude Code's own updates off in every
//! session; a boot that finds it installed installs nothing; a release that does not exist fails
//! at once by name; the latest again lifts the pin; a later boot with another release switches
//! to it (last: the only step after the first that downloads). `E2E_CLAUDE_PIN` (2.1.325) and
//! `E2E_CLAUDE_SWITCH` (2.1.329) choose the two releases; `E2E_CLAUDE_REUSE` keeps the last
//! account instead of a fresh one.

use std::time::{Duration, Instant};

use anyhow::{Context, bail};
use cm_instance::{ClaudeCodeState, InstanceRuntime, InstanceState, Provisioning, StopMode};
use cm_model::ClaudeVersion;

use crate::env::Env;
use crate::guest;

const SETUP_LIMIT: Duration = Duration::from_secs(45 * 60);
/// Releases that are never published: the patch has more digits than any release.
const UNRELEASED: &str = "2.1.99999";

fn release(variable: &str, default: &str) -> anyhow::Result<ClaudeVersion> {
    let text = std::env::var(variable).unwrap_or_else(|_| default.to_owned());
    ClaudeVersion::parse(&text).with_context(|| format!("{variable}={text}"))
}

pub async fn claude_version(env: &mut Env) -> anyhow::Result<()> {
    let pin = release("E2E_CLAUDE_PIN", "2.1.325")?;
    let switch = release("E2E_CLAUDE_SWITCH", "2.1.329")?;
    // E2E_CLAUDE_REUSE keeps the last e2e account (Claude Code may be half set up there).
    let is_reused = std::env::var_os("E2E_CLAUDE_REUSE").is_some()
        && env
            .path(&format!("instances/{}/instance.json", env.id))
            .exists();
    if !is_reused {
        env.reset_instance()?;
    }
    let runtime = env.runtime(0);
    if !is_reused {
        runtime.create().await?;
    }
    env.report
        .note("account", if is_reused { "reused" } else { "fresh" });
    let result = steps(env, &runtime, pin, switch).await;
    runtime.stop(StopMode::Graceful).await?;
    result
}

async fn steps(
    env: &mut Env,
    runtime: &InstanceRuntime,
    pin: ClaudeVersion,
    switch: ClaudeVersion,
) -> anyhow::Result<()> {
    // First setup, held to `pin`.
    runtime.set_claude_version(Some(pin));
    let took = start(runtime).await?;
    check_setup(
        env,
        runtime,
        "first setup installs the pinned release",
        pin,
        took,
    )
    .await?;
    check_pinned(env, runtime, Some(pin)).await?;
    let downloads = guest::sh(
        runtime,
        "ls -la ~/.claude/downloads ~/.local/share/claude/versions 2>&1; readlink ~/.local/bin/claude",
    )
    .await?;
    env.report.note(
        "Claude Code files",
        downloads.stdout.trim().replace('\n', " | "),
    );

    // A boot that finds the pinned release installed changes nothing.
    let installs = installer_lines(env);
    restart(runtime).await?;
    let state = wait_for_setup(runtime).await?;
    env.report.check(
        "a boot with the pinned release in place does not reinstall",
        is_done(&state)
            && installer_lines(env) == installs
            && claude_code(runtime).is_some_and(|state| state.version == Some(pin.to_string())),
        format!("{state:?}, {:?}", claude_code(runtime)),
    );

    // A release that does not exist.
    let unreleased = ClaudeVersion::parse(UNRELEASED)?;
    runtime.set_claude_version(Some(unreleased));
    env.report.check(
        "a new choice waits for the next boot",
        claude_code(runtime).is_some_and(|state| state.pinned == Some(pin)),
        format!("{:?}", claude_code(runtime)),
    );
    restart(runtime).await?;
    let started = Instant::now();
    let state = wait_for_setup(runtime).await?;
    env.report.check(
        "a release that does not exist fails at once by name",
        state
            == InstanceState::Ready {
                provisioning: Provisioning::Unreleased(unreleased),
            },
        format!("{state:?} after {:.1}s", started.elapsed().as_secs_f64()),
    );
    let still = guest::sh(runtime, "claude --version").await?;
    env.report.check(
        "the installed release stays when the new one does not exist",
        still.stdout.starts_with(&format!("{pin} ")),
        still.stdout.trim(),
    );

    // The latest again: the pin goes and Claude Code updates itself again; nothing installs.
    runtime.set_claude_version(None);
    let installs = installer_lines(env);
    restart(runtime).await?;
    let state = wait_for_setup(runtime).await?;
    check_pinned(env, runtime, None).await?;
    env.report.check(
        "lifting the pin installs nothing",
        is_done(&state)
            && installer_lines(env) == installs
            && claude_code(runtime).is_some_and(|state| state.pinned.is_none()),
        format!("{state:?}, {:?}", claude_code(runtime)),
    );

    // Another release, at the next boot: a download, so last, and on its own.
    let settings_before = claude_settings(runtime).await?;
    env.report
        .note("Claude Code settings before the switch", &settings_before);
    runtime.set_claude_version(Some(switch));
    restart(runtime).await?;
    match wait_settled(runtime).await {
        Ok(took) => {
            check_setup(
                env,
                runtime,
                "the next boot switches to the new release",
                switch,
                took,
            )
            .await?;
            check_pinned(env, runtime, Some(switch)).await?;
            let settings_after = claude_settings(runtime).await?;
            env.report.note(
                "what installing the release changed in Claude Code's settings",
                settings_change(&settings_before, &settings_after),
            );
        }
        Err(error) => env.report.check(
            "the next boot switches to the new release",
            false,
            format!("{error:#}"),
        ),
    }
    Ok(())
}

fn is_done(state: &InstanceState) -> bool {
    *state
        == InstanceState::Ready {
            provisioning: Provisioning::Done,
        }
}

async fn start(runtime: &InstanceRuntime) -> anyhow::Result<Duration> {
    runtime.ensure_ready().await?;
    wait_settled(runtime).await
}

async fn restart(runtime: &InstanceRuntime) -> anyhow::Result<()> {
    runtime.stop(StopMode::Graceful).await?;
    runtime.ensure_ready().await?;
    Ok(())
}

/// Waits for provisioning to finish successfully.
async fn wait_settled(runtime: &InstanceRuntime) -> anyhow::Result<Duration> {
    let started = Instant::now();
    match wait_for_setup(runtime).await? {
        InstanceState::Ready {
            provisioning: Provisioning::Done,
        } => Ok(started.elapsed()),
        other => bail!("setup ended as {other:?}"),
    }
}

async fn wait_for_setup(runtime: &InstanceRuntime) -> anyhow::Result<InstanceState> {
    let mut state = runtime.state();
    let settled = tokio::time::timeout(
        SETUP_LIMIT,
        state.wait_for(|state| {
            matches!(
                state,
                InstanceState::Ready {
                    provisioning: Provisioning::Done
                        | Provisioning::Failed(_)
                        | Provisioning::Unreleased(_)
                }
            ) || matches!(
                state,
                InstanceState::Ready {
                    provisioning: Provisioning::SwitchFailed { .. }
                }
            ) || !state.is_ready()
        }),
    )
    .await
    .context("setup did not finish")??
    .clone();
    Ok(settled)
}

fn claude_code(runtime: &InstanceRuntime) -> Option<ClaudeCodeState> {
    runtime.claude_code().borrow().clone()
}

/// How many times the guest log says an installer started.
fn installer_lines(env: &Env) -> usize {
    std::fs::read_to_string(env.path("e2e-logs.txt"))
        .map(|text| {
            text.lines()
                .filter(|line| {
                    line.contains("Switching Claude Code")
                        || line.contains("Installing Claude Code")
                })
                .count()
        })
        .unwrap_or_default()
}

async fn check_setup(
    env: &mut Env,
    runtime: &InstanceRuntime,
    name: &str,
    wanted: ClaudeVersion,
    took: Duration,
) -> anyhow::Result<()> {
    let version = guest::sh(runtime, "claude --version").await?;
    env.report.check(
        name,
        version.stdout.starts_with(&format!("{wanted} ")),
        format!(
            "{} in {:.1}s; runtime says {:?}",
            version.stdout.trim(),
            took.as_secs_f64(),
            claude_code(runtime)
        ),
    );
    Ok(())
}

/// Runs `command` with the system `ssh` as a key of this computer's (`set_local_ssh_keys`), through
/// the account's own channel to Linux's SSH server, the way `cm ssh-proxy` carries it.
async fn plain_ssh(env: &Env, runtime: &InstanceRuntime, command: &str) -> anyhow::Result<String> {
    let folder = env.path("ssh-check");
    let _ = std::fs::remove_dir_all(&folder);
    std::fs::create_dir_all(&folder)?;
    let key = folder.join("key");
    let made = std::process::Command::new("ssh-keygen")
        .args(["-q", "-t", "ed25519", "-N", "", "-C", "cm-e2e", "-f"])
        .arg(&key)
        .status()?;
    anyhow::ensure!(made.success(), "ssh-keygen failed");
    let public = std::fs::read_to_string(folder.join("key.pub"))?;
    runtime
        .set_local_ssh_keys(&[public.trim().to_owned()])
        .await?;
    let user = guest::sh(runtime, "id -un").await?.stdout.trim().to_owned();
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await?;
    let port = listener.local_addr()?.port();
    let forward = async {
        let (mut socket, _) = listener.accept().await?;
        let mut server = runtime.open_tcp(22).await?;
        let _ = tokio::io::copy_bidirectional(&mut socket, &mut server).await;
        anyhow::Ok(())
    };
    let command = command.to_owned();
    let ssh = tokio::task::spawn_blocking(move || {
        std::process::Command::new("ssh")
            .args(["-F", "/dev/null", "-i"])
            .arg(&key)
            .args([
                "-p",
                &port.to_string(),
                "-o",
                "StrictHostKeyChecking=no",
                "-o",
                "UserKnownHostsFile=/dev/null",
                "-o",
                "BatchMode=yes",
                "-o",
                "IdentitiesOnly=yes",
                "-o",
                "LogLevel=ERROR",
                &format!("{user}@127.0.0.1"),
                &command,
            ])
            .output()
    });
    let (output, forwarded) = tokio::time::timeout(Duration::from_secs(60), async {
        tokio::join!(ssh, forward)
    })
    .await
    .context("ssh did not finish")?;
    runtime.set_local_ssh_keys(&[]).await?;
    let _ = std::fs::remove_dir_all(&folder);
    forwarded?;
    let output = output??;
    anyhow::ensure!(
        output.status.success(),
        "ssh failed: {}",
        String::from_utf8_lossy(&output.stderr).trim()
    );
    Ok(String::from_utf8_lossy(&output.stdout).into_owned())
}

/// What Claude Code keeps of its own settings: `~/.claude/settings.json` whole, and the
/// top-level keys of `~/.claude.json` with short plain values (nothing that names a token).
async fn claude_settings(runtime: &InstanceRuntime) -> anyhow::Result<String> {
    let ran = guest::sh(
        runtime,
        r#"python3 -I -c '
import json, os
home = os.path.expanduser("~")
def load(name):
    try:
        with open(os.path.join(home, name), encoding="utf-8") as source:
            return json.load(source)
    except Exception as error:
        return "<" + type(error).__name__ + ">"
settings = load(".claude/settings.json")
state = load(".claude.json")
if isinstance(state, dict):
    state = {key: (value if isinstance(value, (bool, int, float, str)) and len(str(value)) <= 60 else "<" + type(value).__name__ + ">")
             for key, value in sorted(state.items())
             if not any(word in key.lower() for word in ("token", "oauth", "key", "secret", "email"))}
print(json.dumps({"settings.json": settings, ".claude.json": state}, sort_keys=True))
'"#,
    )
    .await?;
    Ok(ran.stdout.trim().to_owned())
}

/// What changed between two `claude_settings` readings, key by key.
fn settings_change(before: &str, after: &str) -> String {
    let parse = |text: &str| serde_json::from_str::<serde_json::Value>(text).unwrap_or_default();
    let (before, after) = (parse(before), parse(after));
    let mut changes = Vec::new();
    for file in ["settings.json", ".claude.json"] {
        let (old, new) = (&before[file], &after[file]);
        match (old.as_object(), new.as_object()) {
            (Some(old), Some(new)) => {
                for key in old
                    .keys()
                    .chain(new.keys())
                    .collect::<std::collections::BTreeSet<_>>()
                {
                    if old.get(key) != new.get(key) {
                        changes.push(format!(
                            "{file} {key}: {} -> {}",
                            old.get(key).map_or("-".into(), ToString::to_string),
                            new.get(key).map_or("-".into(), ToString::to_string)
                        ));
                    }
                }
            }
            _ if old != new => changes.push(format!("{file}: {old} -> {new}")),
            _ => {}
        }
    }
    if changes.is_empty() {
        "no change".to_owned()
    } else {
        changes.join("; ")
    }
}

/// The pin record and `DISABLE_AUTOUPDATER` in a plain session, a login shell and what
/// `claude doctor` says of auto-updates.
async fn check_pinned(
    env: &mut Env,
    runtime: &InstanceRuntime,
    pinned: Option<ClaudeVersion>,
) -> anyhow::Result<()> {
    let label = pinned.map_or("latest".to_owned(), |version| version.to_string());
    let record = guest::sh(
        runtime,
        "cat /etc/cm/claude-version 2>/dev/null || echo none",
    )
    .await?;
    let wanted_record = pinned.map_or("none".to_owned(), |version| version.to_string());
    env.report.check(
        &format!("pin record ({label})"),
        record.stdout.trim() == wanted_record,
        record.stdout.trim(),
    );
    let session = guest::sh(runtime, "echo \"${DISABLE_AUTOUPDATER:-unset}\"").await?;
    let login = guest::exec(
        runtime,
        &["bash", "-lc", "echo \"${DISABLE_AUTOUPDATER:-unset}\""],
    )
    .await?;
    let wanted_switch = if pinned.is_some() { "1" } else { "unset" };
    env.report.check(
        &format!("DISABLE_AUTOUPDATER in sessions ({label})"),
        session.stdout.trim() == wanted_switch && login.stdout.trim() == wanted_switch,
        format!(
            "session {}, login shell {}",
            session.stdout.trim(),
            login.stdout.trim()
        ),
    );
    // As `ssh <account> 'command'` from this computer runs it: no session launcher, no login.
    match plain_ssh(env, runtime, "echo \"${DISABLE_AUTOUPDATER:-unset}\"").await {
        Ok(said) => env.report.check(
            &format!("DISABLE_AUTOUPDATER over plain ssh ({label})"),
            said.trim() == wanted_switch,
            said.trim(),
        ),
        Err(error) => env.report.check(
            &format!("DISABLE_AUTOUPDATER over plain ssh ({label})"),
            false,
            format!("{error:#}"),
        ),
    }
    let doctor = guest::sh(
        runtime,
        "timeout 120 claude doctor </dev/null 2>&1 | grep -i 'auto-update' | head -n 3",
    )
    .await?;
    let line = doctor.stdout.trim().replace('\n', " | ");
    let is_off = line.to_lowercase().contains("disabled");
    env.report.check(
        &format!("claude doctor on auto-updates ({label})"),
        if pinned.is_some() {
            is_off
        } else {
            !line.is_empty() && !is_off
        },
        if line.is_empty() {
            format!("no auto-update line: {}", doctor.stderr.trim())
        } else {
            line
        },
    );
    Ok(())
}
