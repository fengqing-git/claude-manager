//! Claude Desktop in the account's Linux, shown through `cm-desktop-display`: this test plays
//! the part of the app's desktop windows.
//!
//! Needs Claude Desktop installed in the test account (`desktop-sh` with an install script)
//! and the display program built for Linux:
//!
//! ```text
//! cargo zigbuild --release --target aarch64-unknown-linux-musl -p cm-desktop-display
//! $CARGO_TARGET_DIR/debug/examples/e2e desktop        # checks; PNGs in $CM_HOME/desktop/
//! $CARGO_TARGET_DIR/debug/examples/e2e desktop-serve  # $CM_HOME/desktop/serve.sock
//! $CARGO_TARGET_DIR/debug/examples/e2e desktop-chooser  # the folder chooser portal
//! $CARGO_TARGET_DIR/debug/examples/e2e desktop-reveal # "Show in file manager" alone
//! $CARGO_TARGET_DIR/debug/examples/e2e desktop-appearance # follows light and dark, corners too
//! $CARGO_TARGET_DIR/debug/examples/e2e desktop-stop   # Linux stops with the app open
//! $CARGO_TARGET_DIR/debug/examples/e2e desktop-scale  # fractional scales, and changing them
//! ```
//!
//! `E2E_DESKTOP_RESET_KEYRING=1` removes the account's login keyring first (one made with
//! another password makes the keyring ask for it in a window of its own).

mod appearance;
mod checks;
mod chooser;
mod chooser_checks;
mod host;
mod input;
mod lifecycle;
mod measure;
mod menus;
mod perf;
mod perf_stats;
mod perf_transport;
mod portal_calls;
mod prepare;
mod reveal;
mod scale;
mod serve;
mod stop;
mod transfer;
mod windows;

pub use appearance::appearance;
pub use checks::desktop;
pub use chooser::chooser;
pub use perf::perf;
pub use reveal::desktop_reveal;
pub use scale::scale;
pub use serve::serve;
pub use stop::desktop_stop;

use std::time::Duration;

use anyhow::Context;
use cm_instance::{ExitStatus, InstanceRuntime, SessionCommand, SessionEvent, SessionRequest};

use crate::env::Env;
use crate::guest::Ran;

/// Installing Claude Desktop downloads a few hundred megabytes through the proxy.
const LONG_COMMAND: Duration = Duration::from_secs(45 * 60);

/// `sh -c script` with a longer limit than `guest::sh`, printing what it wrote. `$SHARE` is a
/// folder shared with this Mac at the same path.
pub async fn long_sh(env: &mut Env, runtime: &InstanceRuntime, script: &str) -> anyhow::Result<()> {
    let share = env.path("desktop/share");
    std::fs::create_dir_all(&share)?;
    runtime
        .set_projects(vec![crate::sharing::project(&share, false)?])
        .await?;
    let share = share.canonicalize()?;
    let script = format!(
        "SHARE={}\n{script}",
        cm_guest::quote(share.to_str().unwrap_or_default())
    );
    let ran = exec_for(runtime, &["sh", "-c", &script], LONG_COMMAND).await?;
    println!("{}{}{:?}", ran.stdout, ran.stderr, ran.status);
    env.report.note("desktop-sh", format!("{:?}", ran.status));
    Ok(())
}

pub async fn exec_for(
    runtime: &InstanceRuntime,
    argv: &[&str],
    limit: Duration,
) -> anyhow::Result<Ran> {
    let mut session = runtime
        .open_session(SessionRequest {
            cwd: "/".into(),
            command: SessionCommand::Exec(argv.iter().map(|word| (*word).to_owned()).collect()),
            pty: None,
            env: Vec::new(),
            is_task: false,
        })
        .await?;
    let (mut stdout, mut stderr) = (Vec::new(), Vec::new());
    let status = tokio::time::timeout(limit, async {
        loop {
            match session.recv().await {
                Some(SessionEvent::Stdout(bytes)) => stdout.extend_from_slice(&bytes),
                Some(SessionEvent::Stderr(bytes)) => stderr.extend_from_slice(&bytes),
                Some(SessionEvent::OpenUrl(_) | SessionEvent::Clipboard(_) | SessionEvent::Eof) => {
                }
                Some(SessionEvent::Exit(status)) => return status,
                None => return ExitStatus::Lost,
            }
        }
    })
    .await
    .context("the command did not finish")?;
    Ok(Ran {
        stdout: String::from_utf8_lossy(&stdout).into_owned(),
        stderr: String::from_utf8_lossy(&stderr).into_owned(),
        status,
    })
}
