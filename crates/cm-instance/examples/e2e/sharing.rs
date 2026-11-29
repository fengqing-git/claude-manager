//! Shared folders at identical paths, added and removed at runtime, writable
//! or read-only, and the conversation-sharing modes. Only folders under
//! `$CM_HOME` are used.

use std::path::Path;
use std::time::Instant;

use cm_instance::{FolderIdentity, InstanceRuntime, Project, SessionSharing};

use crate::env::Env;
use crate::guest;

/// What the daemon would pass: canonical path and identity.
pub fn project(path: &Path, read_only: bool) -> anyhow::Result<Project> {
    Ok(Project {
        path: path.canonicalize()?,
        read_only,
        identity: FolderIdentity::of(path)?,
    })
}

pub async fn projects(env: &mut Env, runtime: &InstanceRuntime) -> anyhow::Result<()> {
    let folder = env.path(&format!("shares/專案 空白 {}", std::process::id()));
    std::fs::create_dir_all(&folder)?;
    std::fs::write(folder.join("hello.txt"), "from the Mac\n")?;
    let path = folder.to_str().unwrap_or_default().to_owned();
    let quoted = cm_guest::quote(&path);

    let started = Instant::now();
    runtime.set_projects(vec![project(&folder, false)?]).await?;
    let added_in = started.elapsed();
    let ran = guest::sh(
        runtime,
        &format!(
            "cat {quoted}/hello.txt && echo 'from Linux' > {quoted}/from-linux.txt && findmnt -no FSTYPE --target {quoted}"
        ),
    )
    .await?;
    let back = std::fs::read_to_string(folder.join("from-linux.txt")).unwrap_or_default();
    env.report.check(
        "add a shared folder at runtime (space + CJK path)",
        ran.stdout.starts_with("from the Mac\n")
            && back == "from Linux\n"
            && ran.stdout.contains("virtiofs"),
        format!(
            "visible at the same path {} ms after set_projects; Linux wrote back: {:?}",
            added_in.as_millis(),
            back.trim()
        ),
    );

    // The same folder, read-only for this account, then writable again, while running.
    let write = format!("touch {quoted}/written-by-linux 2>&1; echo exit=$?");
    runtime.set_projects(vec![project(&folder, true)?]).await?;
    let read_only = guest::sh(runtime, &write).await?;
    let mount_options =
        guest::sh(runtime, &format!("findmnt -no OPTIONS --target {quoted}")).await?;
    runtime.set_projects(vec![project(&folder, false)?]).await?;
    let writable = guest::sh(runtime, &write).await?;
    env.report.check(
        "read-only for this account, then writable, at runtime",
        read_only.stdout.contains("Read-only file system")
            && mount_options.stdout.split(',').next() == Some("ro")
            && writable.stdout.trim() == "exit=0",
        format!(
            "read-only: {:?} (mount {:?}); writable again: {:?}",
            read_only.stdout.trim(),
            mount_options.stdout.trim(),
            writable.stdout.trim()
        ),
    );

    let started = Instant::now();
    runtime.set_projects(Vec::new()).await?;
    let removed_in = started.elapsed();
    let ran = guest::sh(
        runtime,
        &format!("mountpoint -q {quoted} && echo mounted; test -e {quoted}/hello.txt && echo visible; true"),
    )
    .await?;
    env.report.check(
        "remove a shared folder at runtime",
        ran.stdout.trim().is_empty(),
        format!(
            "{} ms; Linux sees: {:?}",
            removed_in.as_millis(),
            ran.stdout.trim()
        ),
    );
    Ok(())
}

pub async fn sessions(env: &mut Env, runtime: &InstanceRuntime) -> anyhow::Result<()> {
    let pool = env.path("conversations");
    let fake_mac = env.path("fake-mac-home/.claude/projects");
    std::fs::create_dir_all(fake_mac.join("from-mac"))?;
    std::fs::write(fake_mac.join("from-mac/conversation.jsonl"), "{}\n")?;

    runtime
        .set_session_sharing(SessionSharing::Instances)
        .await?;
    guest::sh(
        runtime,
        "mkdir -p ~/.claude/projects/e2e && echo '{}' > ~/.claude/projects/e2e/conversation.jsonl",
    )
    .await?;
    let in_pool = pool.join("e2e/conversation.jsonl").is_file();
    env.report.check(
        "sharing with accounts: Linux writes into the pool",
        in_pool,
        format!(
            "{} exists: {in_pool}",
            pool.join("e2e/conversation.jsonl").display()
        ),
    );

    runtime.set_session_sharing(SessionSharing::WithMac).await?;
    let ran = guest::sh(runtime, "ls ~/.claude/projects/").await?;
    env.report.check(
        "sharing with the Mac: Linux sees the Mac's conversations",
        ran.stdout.contains("from-mac") && !ran.stdout.contains("e2e"),
        format!(
            "~/.claude/projects: {:?}",
            ran.stdout.split_whitespace().collect::<Vec<_>>()
        ),
    );

    runtime.set_session_sharing(SessionSharing::Off).await?;
    let ran = guest::sh(
        runtime,
        "findmnt -no SOURCE ~/.claude/projects; ls ~/.claude/projects/",
    )
    .await?;
    env.report.check(
        "sharing off: conversations are local again",
        !ran.stdout.contains("cm[") && !ran.stdout.contains("from-mac"),
        format!("{:?}", ran.stdout.split_whitespace().collect::<Vec<_>>()),
    );
    Ok(())
}
