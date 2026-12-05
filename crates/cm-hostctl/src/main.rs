//! `cm-hostctl`: lets Claude Code in an account's Linux control this computer.
//! See docs/host-control.md.

mod audit;
mod build_slots;
mod check;
mod context;
mod guard;
mod imaging;
mod lease;
mod ledger;
mod paths;
mod platform;
mod protocol;
mod server;
mod shell;
mod tools;

use std::path::PathBuf;
use std::sync::Arc;
use std::time::Duration;

use anyhow::Context as _;
use clap::{Parser, Subcommand};
use tokio::io::BufReader;

use crate::audit::Audit;
use crate::build_slots::BuildSlots;
use crate::context::Context;
use crate::lease::InputLease;
use crate::ledger::Ledger;

#[derive(Parser)]
#[command(
    name = "cm-hostctl",
    version,
    about = "Claude Manager's control of this computer"
)]
struct Cli {
    #[command(subcommand)]
    command: Command,
}

#[derive(Subcommand)]
enum Command {
    /// MCP server on stdin and stdout for one Claude Code session (started by cm-daemon).
    Serve {
        /// The session's working folder on this computer.
        #[arg(long)]
        cwd: Option<PathBuf>,
        /// The Claude Manager account controlling this computer.
        #[arg(long)]
        account: Option<String>,
        /// The account's folder for detached jobs and the call log.
        #[arg(long)]
        state_dir: Option<PathBuf>,
        /// The file every account's control program shares so only one of them moves the
        /// pointer and types at a time.
        #[arg(long)]
        input_lease: Option<PathBuf>,
        /// The folder every account's control program shares so at most two builds, test
        /// suites or package installs run at once.
        #[arg(long)]
        build_slots: Option<PathBuf>,
        /// This connection's own folder for the records of the commands it runs; its name is
        /// the daemon's id of the connection.
        #[arg(long)]
        jobs: Option<PathBuf>,
    },
    /// Status icon and stop shortcut; the daemon drives it through stdin and stdout.
    Guard,
    /// Prints, as JSON, whether this process can reach the screen and the permissions it
    /// needs there.
    Check,
}

fn main() -> anyhow::Result<()> {
    init_logging();
    match Cli::parse().command {
        Command::Serve {
            cwd,
            account,
            state_dir,
            input_lease,
            build_slots,
            jobs,
        } => serve(cwd, account, state_dir, input_lease, build_slots, jobs),
        Command::Guard => guard::run().context("the guard failed"),
        Command::Check => {
            check::run();
            Ok(())
        }
    }
}

fn serve(
    cwd: Option<PathBuf>,
    account: Option<String>,
    state_dir: Option<PathBuf>,
    input_lease: Option<PathBuf>,
    build_slots: Option<PathBuf>,
    jobs: Option<PathBuf>,
) -> anyhow::Result<()> {
    let folder = cwd
        .filter(|folder| folder.is_dir())
        .or_else(|| cm_platform::user_home_dir().ok())
        .unwrap_or_else(std::env::temp_dir);
    if let Some(state) = &state_dir {
        cm_platform::create_private_dir(state).context("creating the state folder")?;
    }
    let (desktop, run_desktop) = platform::run_desktop();
    let audit = state_dir
        .clone()
        .map(|state| Audit::new(state, account.clone()));
    let lease = input_lease
        .zip(account.clone())
        .map(|(path, account)| InputLease::new(path, account));
    let connection = jobs
        .as_deref()
        .and_then(std::path::Path::file_name)
        .map(|name| name.to_string_lossy().into_owned());
    let slots = build_slots
        .zip(account.clone())
        .map(|(folder, account)| BuildSlots::new(folder, account).for_connection(connection));
    let context = Arc::new(
        Context::new(desktop, folder, account, state_dir)
            .with_input_lease(lease)
            .with_build_slots(slots)
            .with_records(jobs.map(Ledger::new)),
    );
    let server = std::thread::spawn(move || -> anyhow::Result<()> {
        let runtime = tokio::runtime::Builder::new_multi_thread()
            .enable_all()
            .build()
            .context("starting the runtime")?;
        let served = runtime.block_on(server::serve(
            BufReader::new(tokio::io::stdin()),
            tokio::io::stdout(),
            context,
            audit,
            terminated(),
        ));
        // A read of stdin cannot be cancelled: asked to stop while it is open, leave it.
        runtime.shutdown_timeout(Duration::from_secs(1));
        served?;
        Ok(())
    });
    // The desktop needs the main thread; it returns once the server drops its handles.
    run_desktop(platform::native());
    server
        .join()
        .map_err(|_| anyhow::anyhow!("the server thread panicked"))?
}

/// Resolves when the daemon asks us to stop (it then stops the process group).
async fn terminated() {
    #[cfg(unix)]
    {
        use tokio::signal::unix::{SignalKind, signal};
        match signal(SignalKind::terminate()) {
            Ok(mut terminate) => {
                terminate.recv().await;
            }
            Err(_) => std::future::pending().await,
        }
    }
    #[cfg(not(unix))]
    std::future::pending::<()>().await;
}

/// Logs go to stderr, which the daemon drains without keeping content.
fn init_logging() {
    let filter = cm_platform::env_override(cm_platform::EnvOverride::Log)
        .and_then(|value| value.into_string().ok())
        .unwrap_or_else(|| "warn".to_owned());
    let _ = tracing_subscriber::fmt()
        .with_writer(std::io::stderr)
        .with_env_filter(tracing_subscriber::EnvFilter::new(filter))
        .try_init();
}
