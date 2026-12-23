//! What the daemon's periodic work in an account's Linux costs the Mac while nobody uses the
//! account: QEMU's and the helper's CPU and wakeups, and Linux's own CPU, over windows of
//! `E2E_PERIODIC_SECS` (120 s by default), each with one job at the daemon's pace, launched the
//! way the daemon launches it:
//!
//! - `quiet`: nothing.
//! - `exec`: a service program that does nothing (`/bin/true`) every 20 s: what one launch costs.
//! - `open`: which conversations are open (`InstanceRuntime::open_conversations`) every 10 s, as
//!   while the conversation list is on screen; `list`: the conversations Linux keeps
//!   (`InstanceRuntime::list_conversations`) every 10 s, as while the list is read from Linux;
//!   `open-once` and `list-once`: the same scripts each started on their own, as before a
//!   helper that stays in Linux answered them.
//! - `mcp`: the persistent MCP registration (`cm-mcp-sync`), then the native MCP scan
//!   (`cm-mcp-account`), every 20 s; `sync` and `scan` are one of the two alone.
//! - `pass`: a daemon pass while someone reads the MCP list: the scan, then the registration only
//!   when the scan's `files` differ from what the last one left (the snapshot never changes
//!   here); `check`: a pass while nobody reads it, with `cm-mcp-files` instead of the scan.
//!
//! `e2e periodic quiet,mcp` picks the windows (all, in the order above, by default).
//! `E2E_SHARE_DIRS` shares a made-up project tree of about that many folders, which the scan
//! walks, and `share` / `unshare` in the list add it and take it away again between windows;
//! `E2E_CLAUDE_JSON_KIB` first grows Linux's `~/.claude.json` to about that size with made-up
//! projects, as long use of Claude Code does.

use std::fmt::Write as _;
use std::path::{Path, PathBuf};
use std::time::Duration;

use anyhow::{Context, bail};
use cm_instance::{
    ExitStatus, FolderIdentity, InstanceRuntime, MCP_ACCOUNT, MCP_FILES, MCP_REGISTRATION, Project,
    SessionEvent,
};
use sha2::{Digest, Sha256};
use tokio::time::Instant;

use crate::env::{self, Env};
use crate::footprint::usage;
use crate::guest;
use crate::timeline::Timeline;

const WINDOW: Duration = Duration::from_secs(120);
const PHASES: &[&str] = &["quiet", "exec", "open", "mcp", "sync", "scan"];
const MORE: &[&str] = &[
    "list",
    "open-once",
    "list-once",
    "pass",
    "check",
    "share",
    "unshare",
];
const CONVERSATION_SCRIPT: &str = include_str!("../../src/conversation_files/conversation.py");
const LIST_SCRIPT: &str = include_str!("../../src/conversation_list/list.py");

/// What a daemon with the built-in feedback server and two of the Mac's own servers sends.
const SNAPSHOT: &str = r#"{"version":1,"mcpServers":{"cm-feedback":{"type":"stdio","command":"/usr/local/libexec/cm/cm-mcp","args":["connect","builtin:feedback"]},"github":{"type":"stdio","command":"/usr/local/libexec/cm/cm-mcp","args":["connect","user:github"]},"docs":{"type":"http","url":"https://mcp.example.com/mcp"}},"projects":{}}"#;

/// Adds made-up projects, shaped like Claude Code's, until the file is about `KIB` KiB.
const GROW_CLAUDE_JSON: &str = r#"
import json, os, sys
path = os.path.expanduser("~/.claude.json")
try:
    config = json.load(open(path))
except (OSError, ValueError):
    config = {}
projects = config.setdefault("projects", {})
target = int(sys.argv[1]) << 10
n = 0
while len(json.dumps(config)) < target:
    n += 1
    projects["/home/made-up/project-%d" % n] = {
        "allowedTools": [], "mcpContextUris": [], "mcpServers": {}, "enabledMcpjsonServers": [],
        "disabledMcpjsonServers": [], "hasTrustDialogAccepted": True,
        "projectOnboardingSeenCount": 3, "hasClaudeMdExternalIncludesApproved": False,
        "lastCost": 1.2345, "lastAPIDuration": 123456, "lastDuration": 654321,
        "lastLinesAdded": 120, "lastLinesRemoved": 30, "lastTotalInputTokens": 123456,
        "lastTotalOutputTokens": 23456, "lastSessionId": "6f1d2c3b-4a5e-4f60-8172-93a4b5c6d7e8",
        "exampleFiles": ["src/main.rs", "src/lib.rs", "README.md", "Cargo.toml", "build.rs"],
        "lastModelUsage": {"claude-opus": {"inputTokens": 1234, "outputTokens": 5678,
                                           "cacheReadInputTokens": 91011, "costUSD": 0.5}},
    }
tmp = path + ".tmp"
with open(tmp, "w") as out:
    json.dump(config, out)
os.chmod(tmp, 0o600)
os.replace(tmp, path)
print(len(projects), os.path.getsize(path))
"#;

pub async fn periodic(
    env: &mut Env,
    runtime: &InstanceRuntime,
    _: &Timeline,
) -> anyhow::Result<()> {
    crate::wait_provisioned(runtime).await?;
    let phases: Vec<String> = match std::env::args().nth(2) {
        Some(list) => list.split(',').map(str::to_owned).collect(),
        None => PHASES.iter().map(|phase| (*phase).to_owned()).collect(),
    };
    if let Some(phase) = phases
        .iter()
        .find(|phase| !PHASES.contains(&phase.as_str()) && !MORE.contains(&phase.as_str()))
    {
        bail!(
            "unknown window {phase:?}; expected some of {},{}",
            PHASES.join(","),
            MORE.join(",")
        );
    }
    let window = number("E2E_PERIODIC_SECS").map_or(WINDOW, Duration::from_secs);
    let mut setup = String::new();
    let mut roots = Vec::new();
    let mut shared = Vec::new();
    if let Some(dirs) = number("E2E_SHARE_DIRS").filter(|dirs| *dirs > 0) {
        let project = share_made_up_tree(env, runtime, dirs).await?;
        let _ = write!(
            setup,
            "shared {} ({dirs} folders); ",
            project.path.display()
        );
        roots.push(project.path.to_string_lossy().into_owned());
        shared.push(project);
    }
    if let Some(kib) = number("E2E_CLAUDE_JSON_KIB").filter(|kib| *kib > 0) {
        let script = format!("python3 -I -c {} {kib}", cm_guest::quote(GROW_CLAUDE_JSON));
        let ran = guest::sh(runtime, &script).await?;
        if !ran.status.is_success() {
            bail!("could not grow ~/.claude.json: {}", ran.stderr);
        }
        let _ = write!(
            setup,
            "~/.claude.json projects, bytes: {}; ",
            ran.stdout.trim()
        );
    }
    let scan =
        serde_json::json!({"version": 1, "operation": "scan", "projects": roots}).to_string();
    let [qemu] = env.account_qemu()[..] else {
        bail!("expected exactly one QEMU started by this test");
    };
    let helper = env.helper_pid().context("no helper process")?;
    // Settle: the first registration writes the file, later ones find nothing to do.
    let mut registered = Some(sync(runtime).await?);
    scan_vm(runtime, &scan).await?;
    tokio::time::sleep(Duration::from_secs(30)).await;

    let mut text = format!(
        "{setup}window {} s\nphase\tQEMU CPU\tQEMU idle wakeups/s\tQEMU interrupt wakeups/s\thelper CPU\thelper idle wakeups/s\tLinux CPU\truns (median, max ms)\n",
        window.as_secs()
    );
    for phase in &phases {
        let line = match phase.as_str() {
            "share" | "unshare" => {
                let projects = if phase == "share" {
                    shared.clone()
                } else {
                    Vec::new()
                };
                runtime.set_projects(projects).await?;
                tokio::time::sleep(Duration::from_secs(10)).await;
                format!("{phase}d")
            }
            _ => {
                let job = Job {
                    phase,
                    scan: &scan,
                    registered: &mut registered,
                };
                measure(runtime, qemu, helper, job, window).await?
            }
        };
        println!("{line}");
        text.push_str(&line);
        text.push('\n');
    }
    std::fs::write(env.path("periodic.tsv"), &text)?;
    env.report.note("periodic", text);
    Ok(())
}

/// One window's job, and what the registration last left (`files`), for `pass`.
struct Job<'a> {
    phase: &'a str,
    scan: &'a str,
    registered: &'a mut Option<String>,
}

async fn measure(
    runtime: &InstanceRuntime,
    qemu: u32,
    helper: u32,
    job: Job<'_>,
    window: Duration,
) -> anyhow::Result<String> {
    let Job {
        phase,
        scan,
        registered,
    } = job;
    let every = match phase {
        "quiet" => None,
        "open" | "list" | "open-once" | "list-once" => Some(Duration::from_secs(10)),
        _ => Some(Duration::from_secs(20)),
    };
    let guest_before = guest_jiffies(runtime).await?;
    let host_before = Host::take(qemu, helper)?;
    let started = Instant::now();
    let deadline = started + window;
    let mut runs = Vec::new();
    if let Some(every) = every {
        let mut ticks = tokio::time::interval(every);
        loop {
            tokio::select! {
                () = tokio::time::sleep_until(deadline) => break,
                _ = ticks.tick() => {}
            }
            let run = Instant::now();
            match phase {
                "exec" => service(runtime, &["/bin/true"], "").await.map(drop)?,
                "open" => runtime.open_conversations().await.map(drop)?,
                "list" => runtime.list_conversations(&[]).await.map(drop)?,
                "open-once" => {
                    let argv = ["python3", "-I", "-c", CONVERSATION_SCRIPT, "open"];
                    service(runtime, &argv, "").await.map(drop)?;
                }
                "list-once" => {
                    let argv = ["python3", "-I", "-c", LIST_SCRIPT];
                    service(runtime, &argv, "").await.map(drop)?;
                }
                "mcp" => {
                    *registered = Some(sync(runtime).await?);
                    scan_vm(runtime, scan).await?;
                }
                "sync" => *registered = Some(sync(runtime).await?),
                "pass" | "check" => {
                    let files = if phase == "pass" {
                        scan_vm(runtime, scan).await?
                    } else {
                        // The daemon hashes what cm-mcp-files prints, as here.
                        let lines = service(runtime, &[MCP_FILES], "").await?;
                        let lines = lines.strip_suffix('\n').unwrap_or(&lines);
                        Sha256::digest(lines.as_bytes())
                            .iter()
                            .map(|byte| format!("{byte:02x}"))
                            .collect()
                    };
                    if *registered != Some(files) {
                        *registered = Some(sync(runtime).await?);
                    }
                }
                _ => drop(scan_vm(runtime, scan).await?),
            }
            runs.push(run.elapsed());
        }
    }
    tokio::time::sleep_until(deadline).await;
    let host_after = Host::take(qemu, helper)?;
    let seconds = started.elapsed().as_secs_f64();
    let guest_after = guest_jiffies(runtime).await?;
    runs.sort();
    let runs = match (runs.get(runs.len() / 2), runs.last()) {
        (Some(median), Some(max)) => format!(
            "{} ({}, {})",
            runs.len(),
            median.as_millis(),
            max.as_millis()
        ),
        _ => "0".to_owned(),
    };
    let share = |before: Option<f64>, after: Option<f64>| match (before, after) {
        (Some(before), Some(after)) => format!("{:.2}%", (after - before) / seconds * 100.0),
        _ => "?".to_owned(),
    };
    let rate =
        |before: u64, after: u64| format!("{:.1}", after.saturating_sub(before) as f64 / seconds);
    let linux = (guest_after.0 - guest_before.0) as f64
        / (guest_after.1 - guest_before.1).max(1) as f64
        * guest_after.2 as f64
        * 100.0;
    Ok(format!(
        "{phase}\t{}\t{}\t{}\t{}\t{}\t{linux:.2}%\t{runs}",
        share(host_before.qemu_cpu, host_after.qemu_cpu),
        rate(host_before.qemu_idle, host_after.qemu_idle),
        rate(host_before.qemu_interrupt, host_after.qemu_interrupt),
        share(host_before.helper_cpu, host_after.helper_cpu),
        rate(host_before.helper_idle, host_after.helper_idle),
    ))
}

struct Host {
    qemu_cpu: Option<f64>,
    helper_cpu: Option<f64>,
    qemu_idle: u64,
    qemu_interrupt: u64,
    helper_idle: u64,
}

impl Host {
    fn take(qemu: u32, helper: u32) -> anyhow::Result<Self> {
        let (qemu_usage, helper_usage) = (usage(qemu)?, usage(helper)?);
        Ok(Self {
            qemu_cpu: env::cpu_seconds(qemu),
            helper_cpu: env::cpu_seconds(helper),
            qemu_idle: qemu_usage.ri_pkg_idle_wkups,
            qemu_interrupt: qemu_usage.ri_interrupt_wkups,
            helper_idle: helper_usage.ri_pkg_idle_wkups,
        })
    }
}

/// Busy and all jiffies of every CPU in Linux, and how many CPUs there are.
async fn guest_jiffies(runtime: &InstanceRuntime) -> anyhow::Result<(u64, u64, usize)> {
    let ran = guest::sh(runtime, "cat /proc/stat").await?;
    let mut lines = ran.stdout.lines();
    let total: Vec<u64> = lines
        .next()
        .and_then(|line| line.strip_prefix("cpu "))
        .context("no cpu line in /proc/stat")?
        .split_whitespace()
        .filter_map(|field| field.parse().ok())
        .collect();
    let cpus = lines.filter(|line| line.starts_with("cpu")).count();
    let [user, nice, system, idle, iowait, irq, softirq, steal, ..] = total[..] else {
        bail!("short cpu line in /proc/stat");
    };
    let busy = user + nice + system + irq + softirq + steal;
    Ok((busy, busy + idle + iowait, cpus))
}

/// The registration's `files` once it is done.
async fn sync(runtime: &InstanceRuntime) -> anyhow::Result<String> {
    let reply = service(runtime, &[MCP_REGISTRATION], SNAPSHOT).await?;
    files(&reply).with_context(|| format!("the registration said {reply:?}"))
}

/// The scan's `files`.
async fn scan_vm(runtime: &InstanceRuntime, request: &str) -> anyhow::Result<String> {
    let reply = service(runtime, &[MCP_ACCOUNT], request).await?;
    if !reply.contains("\"ok\":true") {
        bail!("the scan said {reply:?}");
    }
    files(&reply).with_context(|| format!("the scan said {reply:?}"))
}

fn files(reply: &str) -> Option<String> {
    let reply: serde_json::Value = serde_json::from_str(reply).ok()?;
    reply["files"].as_str().map(str::to_owned)
}

/// Runs `argv` as the daemon runs its own programs in Linux, `stdin` in, stdout back.
async fn service(runtime: &InstanceRuntime, argv: &[&str], stdin: &str) -> anyhow::Result<String> {
    let mut session = runtime
        .open_service(argv.iter().map(|word| (*word).to_owned()).collect())
        .await?;
    let input = session.input().clone();
    if !stdin.is_empty() {
        input.write(stdin.as_bytes().to_vec()).await?;
    }
    input.eof().await?;
    let mut output = Vec::new();
    let status = loop {
        match session.recv().await {
            Some(SessionEvent::Stdout(bytes)) => output.extend_from_slice(&bytes),
            Some(SessionEvent::Exit(status)) => break status,
            None => break ExitStatus::Lost,
            Some(_) => {}
        }
    };
    let output = String::from_utf8_lossy(&output).into_owned();
    if status != ExitStatus::Code(0) {
        bail!("{} ended with {status:?}: {output}", argv[0]);
    }
    Ok(output)
}

/// Shares [`made_up_tree`] with Linux, and nothing else.
pub async fn share_made_up_tree(
    env: &Env,
    runtime: &InstanceRuntime,
    dirs: u64,
) -> anyhow::Result<Project> {
    let path = made_up_tree(&env.path("shares"), dirs)?;
    let project = Project {
        identity: FolderIdentity::of(&path)?,
        path,
        read_only: false,
    };
    runtime.set_projects(vec![project.clone()]).await?;
    Ok(project)
}

/// A project-like tree of about `dirs` folders, three levels deep, a small file in each.
fn made_up_tree(shares: &Path, dirs: u64) -> anyhow::Result<PathBuf> {
    let root = shares.join(format!("tree-{dirs}"));
    if root.join(".complete").exists() {
        return Ok(root.canonicalize()?);
    }
    let fan = (1..)
        .find(|fan: &u64| fan + fan * fan + fan * fan * fan >= dirs)
        .unwrap_or(1);
    let mut made = 0;
    'outer: for first in 0..fan {
        for second in 0..=fan {
            for third in 0..=fan {
                let mut path = root.join(format!("module-{first}"));
                if second > 0 {
                    path.push(format!("part-{second}"));
                }
                if third > 0 {
                    if second == 0 {
                        continue;
                    }
                    path.push(format!("piece-{third}"));
                }
                std::fs::create_dir_all(&path)?;
                std::fs::write(path.join("notes.md"), "made up\n")?;
                made += 1;
                if made >= dirs {
                    break 'outer;
                }
            }
        }
    }
    std::fs::write(root.join(".complete"), "")?;
    Ok(root.canonicalize()?)
}

pub fn number(name: &str) -> Option<u64> {
    std::env::var(name).ok()?.parse().ok()
}
