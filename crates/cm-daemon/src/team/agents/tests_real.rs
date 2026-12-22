//! Real runs of the catalog's CLIs installed on this computer: detection as the daemon does
//! it (the user's login shell `PATH`), then one tiny task each in a throwaway git folder,
//! started the way a task starts them. They use the user's own sign-ins and a little of
//! their usage, so they are ignored by default and print what happened instead of asserting.
//!
//! Run, naming the catalog ids to try:
//! `CATALOG_REAL_RUN=opencode,goose TMPDIR=/private/tmp cargo test -p cm-daemon --features fake
//! --lib real_catalog_runs -- --ignored --nocapture`
//!
//! `CATALOG_REAL_MODEL` and `CATALOG_REAL_EFFORT` choose both for those runs, as a card does.
#![cfg(unix)]

use std::path::PathBuf;
use std::time::{Duration, Instant};

use bytes::Bytes;
use cm_proto::HostAgentKind;

use super::catalog::{self, set_variables};
use super::command::{Choice, Files};
use super::computer::Computer;
use super::plain;
use super::process::Launch;
use crate::children::ChildRegistry;
use crate::mcp::LoginEnvironment;
use crate::runtime::{SessionInput, SessionOutput};
use crate::team::stream::Said;

const TASK: &str = "Run the shell command `echo OK > ok.txt` in the current folder, then \
                    reply with the single word DONE and nothing else.";
const LIMIT: Duration = Duration::from_secs(300);

#[tokio::test]
#[ignore = "runs real agent CLIs with the user's own sign-ins"]
async fn real_catalog_runs() {
    let wanted = std::env::var("CATALOG_REAL_RUN").unwrap_or_default();
    let home = cm_platform::user_home_dir().unwrap();
    let scratch = tempfile::Builder::new()
        .prefix("cm-real-")
        .tempdir_in("/private/tmp")
        .unwrap();
    let pids = scratch.path().join("pids");
    std::fs::create_dir_all(&pids).unwrap();
    let computer = Computer::new(
        LoginEnvironment::new(home.clone()),
        ChildRegistry::new(pids),
        home,
        None,
    );
    let detected = computer.detect().await;
    println!("detected on this computer:");
    for found in &detected {
        println!(
            "  {:<20} {:<55} {}",
            found
                .cli
                .as_ref()
                .map_or_else(|| format!("{:?}", found.kind), |cli| cli.name.clone()),
            found.program,
            found.version.as_deref().unwrap_or("?")
        );
    }
    for id in wanted.split(',').map(str::trim).filter(|id| !id.is_empty()) {
        let cli = catalog::find(id).unwrap_or_else(|| panic!("{id} is not in the catalog"));
        let Some(found) = detected.iter().find(|found| {
            found.kind == HostAgentKind::Cli
                && found.cli.as_ref().is_some_and(|known| known.id == id)
        }) else {
            println!("\n== {id}: not found on PATH");
            continue;
        };
        let folder = scratch.path().join(id);
        std::fs::create_dir_all(&folder).unwrap();
        let mut git = std::process::Command::new("/usr/bin/git");
        git.args(["init", "-q"]).current_dir(&folder);
        cm_platform::std_child_output(&mut git).unwrap();
        let model = std::env::var("CATALOG_REAL_MODEL").ok();
        let effort = std::env::var("CATALOG_REAL_EFFORT").ok();
        let choice = Choice {
            model: model.as_deref(),
            effort: effort.as_deref(),
        };
        let patch = scratch.path().join(format!("{id}.yml"));
        let chosen = cli.patch(choice).map(|text| {
            std::fs::write(&patch, text).unwrap();
            patch.as_path()
        });
        let files = Files {
            text: None,
            choice: chosen,
        };
        let (args, input) = cli.launch(choice, TASK, files);
        let mut env = computer.environment().await;
        cli.environment(&mut env, &folder, choice);
        // `CATALOG_REAL_SET=NAME=value;…`: for a CLI whose own state needs moving aside.
        let extra = std::env::var("CATALOG_REAL_SET").unwrap_or_default();
        let extra: Vec<(&str, &str)> = extra
            .split(';')
            .filter_map(|pair| pair.split_once('='))
            .collect();
        set_variables(&mut env, &extra);
        let launch = Launch {
            program: PathBuf::from(&found.program),
            args,
            env,
            cwd: folder.clone(),
        };
        let started = Instant::now();
        let mut process = computer.spawn(&launch).unwrap();
        process
            .input
            .send(SessionInput::Data(Bytes::from(input)))
            .await
            .unwrap();
        process.input.send(SessionInput::Eof).await.unwrap();
        let mut reader = plain::Reader::default();
        let mut steps = Vec::new();
        let mut stderr = Vec::new();
        let mut ended = None;
        let mut is_stopped = false;
        let limit = std::env::var("CATALOG_REAL_LIMIT")
            .ok()
            .and_then(|seconds| seconds.parse().ok())
            .map_or(LIMIT, Duration::from_secs);
        let deadline = tokio::time::sleep(limit);
        tokio::pin!(deadline);
        loop {
            tokio::select! {
                output = process.output.recv() => match output {
                    Some(SessionOutput::Stdout(bytes)) => {
                        for said in reader.push(&bytes) {
                            if let Said::ToolUse { step, .. } = said {
                                steps.push(step);
                            }
                        }
                    }
                    Some(SessionOutput::Stderr(bytes)) => {
                        if stderr.len() < 4096 {
                            stderr.extend_from_slice(&bytes);
                        }
                    }
                    Some(SessionOutput::Exit(exit)) => {
                        ended = Some((exit, reader.end(exit)));
                        break;
                    }
                    Some(SessionOutput::Clipboard(_)) => {}
                    None => break,
                },
                () = &mut deadline, if !is_stopped => {
                    is_stopped = true;
                    process.terminate.cancel();
                    println!("\n== {id}: still running after {} s; stopped", limit.as_secs());
                }
            }
        }
        let file = std::fs::read_to_string(folder.join("ok.txt")).ok();
        println!(
            "\n== {id} ({}): {:.0} s",
            found.version.as_deref().unwrap_or("?"),
            started.elapsed().as_secs_f64()
        );
        println!("   args: {:?}", launch.args);
        println!("   steps seen: {}", steps.len());
        if let Some(last) = steps.last() {
            println!("   last step: {last}");
        }
        match ended {
            Some((exit, Said::Finished { text, is_error })) => {
                println!("   exit: {exit:?}, failed: {is_error}");
                println!(
                    "   report: {:?}",
                    text.chars().take(600).collect::<String>()
                );
            }
            Some((exit, _)) => println!("   exit: {exit:?}"),
            None => println!("   no exit seen"),
        }
        println!("   ok.txt: {file:?}");
        let stderr = String::from_utf8_lossy(&stderr);
        let stderr: String = stderr.chars().take(600).collect();
        println!("   stderr: {stderr:?}");
    }
}
