//! `cm-plugin`: checks, builds and packs a Claude Manager plugin the way the store takes it.

use std::io::{self, Write};
use std::path::PathBuf;
use std::process::ExitCode;

use clap::{Args, Parser, Subcommand};
use cm_plugin_cli::messages;
use cm_plugin_cli::{Lang, Options, Progress, Report, Runner};

#[derive(Parser)]
#[command(
    name = "cm-plugin",
    version,
    about = "Checks, builds and packs a Claude Manager plugin the way the store takes it"
)]
struct Cli {
    #[command(subcommand)]
    command: Command,
}

#[derive(Subcommand)]
enum Command {
    /// Check cm-plugin.json, the files it names, the dependencies and the folder
    Check(Common),
    /// Download the dependencies into a folder, without running anything of theirs
    Fetch {
        #[command(flatten)]
        common: Common,
        /// The folder to put them in
        #[arg(long, value_name = "FOLDER")]
        into: PathBuf,
    },
    /// Check, then build plugin.wasm
    Build {
        #[command(flatten)]
        common: Common,
        #[command(flatten)]
        building: Building,
    },
    /// Check, build and pack the store package <slug>-<version>.zip
    Pack {
        #[command(flatten)]
        common: Common,
        #[command(flatten)]
        building: Building,
        /// Where to write the zip [default: the target folder]
        #[arg(long, value_name = "FOLDER")]
        out: Option<PathBuf>,
    },
    /// Check, then zip the source to submit, <slug>-<version>-source.zip
    Source {
        #[command(flatten)]
        common: Common,
        /// Where to write the zip [default: the target folder]
        #[arg(long, value_name = "FOLDER")]
        out: Option<PathBuf>,
    },
}

#[derive(Args)]
struct Common {
    /// The plugin's folder
    #[arg(default_value = ".")]
    folder: PathBuf,
    /// Print one JSON object with everything found and made, for programs
    #[arg(long)]
    json: bool,
    /// Show what cargo, npm and jco say on standard error, also with --json
    #[arg(long)]
    verbose: bool,
    /// While working, write each step, the tools' output and the compilers' problems to standard
    /// error, one JSON object per line, for programs
    #[arg(long)]
    progress: bool,
    /// The plugin SDK's folder, when the plugin reaches its packages by a path (until the SDK
    /// is published on crates.io and npm)
    #[arg(long, value_name = "FOLDER")]
    sdk: Option<PathBuf>,
    /// The language of the messages, such as zh-TW, zh-CN or en; English for one cm-plugin
    /// does not speak [default: the system's]
    #[arg(long, value_name = "LANGUAGE")]
    lang: Option<String>,
}

#[derive(Args)]
struct Building {
    /// Never use the network: take the dependencies from --vendor or an earlier build
    #[arg(long)]
    offline: bool,
    /// Take the dependencies from this folder, made by `cm-plugin fetch`
    #[arg(long, value_name = "FOLDER")]
    vendor: Option<PathBuf>,
    /// Where the build works and leaves plugin.wasm [default: target/cm-plugin in the plugin's folder]
    #[arg(long, value_name = "FOLDER")]
    target_dir: Option<PathBuf>,
}

fn main() -> ExitCode {
    let cli = Cli::parse();
    let (common, report) = match &cli.command {
        Command::Check(common) => (
            common,
            cm_plugin_cli::check(&common.folder, &options(common, None, None)),
        ),
        Command::Fetch { common, into } => (
            common,
            cm_plugin_cli::fetch(&common.folder, into, &options(common, None, None)),
        ),
        Command::Build { common, building } => (
            common,
            cm_plugin_cli::build(&common.folder, &options(common, Some(building), None)),
        ),
        Command::Pack {
            common,
            building,
            out,
        } => (
            common,
            cm_plugin_cli::pack(
                &common.folder,
                &options(common, Some(building), out.clone()),
            ),
        ),
        Command::Source { common, out } => (
            common,
            cm_plugin_cli::source(&common.folder, &options(common, None, out.clone())),
        ),
    };
    let lang = common
        .lang
        .as_deref()
        .map_or_else(Lang::system, Lang::from_tag);
    finish(common.json, lang, &report)
}

fn options(common: &Common, building: Option<&Building>, out: Option<PathBuf>) -> Options {
    let mut runner = Runner::default();
    runner.show = !common.json || common.verbose;
    if common.progress {
        runner.progress = Progress::stderr();
    }
    Options {
        sdk: common.sdk.clone(),
        target_dir: building.and_then(|building| building.target_dir.clone()),
        vendor: building.and_then(|building| building.vendor.clone()),
        offline: building.is_some_and(|building| building.offline),
        out,
        runner,
        ..Options::default()
    }
}

fn finish(json: bool, lang: Lang, report: &Report) -> ExitCode {
    let text = if json {
        let mut text = serde_json::to_string_pretty(&report.to_json(lang)).unwrap_or_default();
        text.push('\n');
        text
    } else {
        messages::human(report, lang)
    };
    let mut stdout = io::stdout().lock();
    let _ = stdout.write_all(text.as_bytes());
    let _ = stdout.flush();
    ExitCode::from(u8::try_from(report.outcome().exit_code()).unwrap_or(1))
}
