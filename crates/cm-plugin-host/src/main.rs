//! The plugin host: one process per running WebAssembly plugin, started by the daemon. It
//! speaks the plugin channel on its standard input and output, runs the plugin's precompiled
//! component with Wasmtime, and keeps the operating system's sandbox around itself.
//!
//! - `run` serves one plugin until the daemon closes its standard input.
//! - `precompile` compiles a plugin's component once, at install time, into the only kind of
//!   file `run` loads.
//! - `delete-sandbox` deletes what the sandbox keeps of a plugin once its data is gone.

mod alloc;
mod api;
mod busy;
mod cache;
mod channel;
mod code;
mod convert;
mod engine;
mod exports;
mod imports;
mod limits;
mod link;
mod precompile;
mod run;
mod sandbox;
mod state;

use std::path::PathBuf;
use std::process::ExitCode;
use std::time::Duration;

use clap::{Parser, Subcommand};

/// The longest a plugin may keep the processor without yielding (`docs/plugin-host.md`〈上限〉).
const BUSY_LIMIT: Duration = Duration::from_secs(30);

#[derive(Debug, Parser)]
#[command(
    name = "cm-plugin-host",
    version,
    about = "Runs one Claude Manager plugin in a sandbox"
)]
struct Cli {
    #[command(subcommand)]
    command: Command,
}

#[derive(Debug, Subcommand)]
enum Command {
    /// Serve one plugin on standard input and output until standard input closes.
    Run {
        /// The plugin's slug, as its hello says it.
        #[arg(long)]
        plugin: String,
        #[arg(long)]
        version: String,
        /// The `.cwasm` that `precompile` wrote for it.
        #[arg(long)]
        component: PathBuf,
        /// The most memory the plugin may use; none for official plugins.
        #[arg(long, value_parser = clap::value_parser!(u32).range(16..=16384))]
        memory_mib: Option<u32>,
        /// Shorter limits for tests of the limits.
        #[arg(long, hide = true, value_parser = clap::value_parser!(u64).range(100..=30_000))]
        busy_limit_ms: Option<u64>,
        /// Already inside the sandbox: the Windows launcher passes the component as a handle.
        #[cfg(windows)]
        #[arg(long, hide = true)]
        sandboxed: Option<usize>,
    },
    /// Compile a plugin's component for this computer, unless `out` already holds it.
    Precompile {
        /// The plugin's `.wasm` component.
        component: PathBuf,
        /// Where the `.cwasm` goes.
        out: PathBuf,
        /// Already inside the sandbox: the Windows launcher passes both files as handles.
        #[cfg(windows)]
        #[arg(long, hide = true, num_args = 2)]
        sandboxed: Option<Vec<usize>>,
    },
    /// Delete what the sandbox keeps of a plugin whose data is gone for good: its AppContainer
    /// profile on Windows. Nothing on macOS.
    DeleteSandbox {
        /// The plugin's slug, as `run` was given it.
        #[arg(long)]
        plugin: String,
    },
}

/// How the process ends; the daemon restarts a plugin whatever the code, the codes are for
/// people and for the installer.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Exit {
    /// Standard input closed.
    Done = 0,
    /// The host could not start, or the channel broke.
    Failed = 1,
    /// The `.cwasm` is not this host's own or is out of date: precompile it again.
    Stale = 3,
    /// The plugin trapped, ran out of time or memory, or failed after it started.
    Crashed = 4,
}

impl From<Exit> for ExitCode {
    fn from(exit: Exit) -> Self {
        ExitCode::from(exit as u8)
    }
}

fn main() -> ExitCode {
    let cli = Cli::parse();
    let exit = match cli.command {
        Command::Run {
            plugin,
            version,
            component,
            memory_mib,
            busy_limit_ms,
            #[cfg(windows)]
            sandboxed,
        } => {
            let options = run::Options {
                plugin,
                version,
                component,
                memory: memory_mib.map(|mib| u64::from(mib) << 20),
                busy_limit: busy_limit_ms.map_or(BUSY_LIMIT, Duration::from_millis),
                #[cfg(windows)]
                sandboxed,
            };
            run::main(options)
        }
        Command::Precompile {
            component,
            out,
            #[cfg(windows)]
            sandboxed,
        } => {
            let options = precompile::Options {
                component,
                out,
                #[cfg(windows)]
                sandboxed,
            };
            precompile::main(&options)
        }
        Command::DeleteSandbox { plugin } => match sandbox::delete(&plugin) {
            Ok(()) => Exit::Done,
            Err(error) => {
                eprintln!("cm-plugin-host: the sandbox of {plugin} could not be deleted: {error}");
                Exit::Failed
            }
        },
    };
    exit.into()
}
