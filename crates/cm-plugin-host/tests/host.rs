//! The host as the daemon runs it. Tests marked `ignore` need the test plugin built with the
//! WebAssembly toolchain: `just test-plugin-host` builds it and runs them.
#![allow(clippy::unwrap_used)]

mod support;

use std::time::{Duration, Instant};

use cm_plugin_channel::exports::{
    LIFECYCLE_START, LIFECYCLE_STOP, TOOLS_CALL, TOOLS_LIST, UI_MESSAGES_ON_MESSAGE,
};
use cm_plugin_channel::{
    EndReason, EventMessage, ExportErrorCode, FromDaemon, FromPlugin, LogLevel, Unsubscribe,
};
use pretty_assertions::assert_eq;
use serde_json::{Value, json};
use support::{Host, compiled, plugin, precompile, scratch};

async fn started(
    config: &str,
    extra: &[&str],
) -> (Host, Result<Value, cm_plugin_channel::ExportError>) {
    let mut host = Host::start(compiled(), extra).await;
    let id = host
        .invoke(LIFECYCLE_START, json!({"config": config}))
        .await;
    let reply = host.reply(id).await;
    (host, reply)
}

fn crashed(reply: &Result<Value, cm_plugin_channel::ExportError>) -> bool {
    matches!(reply, Err(error) if error.code == ExportErrorCode::Crashed)
}

#[test]
fn deleting_the_sandbox_of_a_plugin_that_never_ran_is_fine() {
    let output = std::process::Command::new(support::host_program())
        .args(["delete-sandbox", "--plugin", "never-ran-here"])
        .output()
        .unwrap();
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
}

#[test]
#[cfg_attr(
    windows,
    ignore = "the sandboxed copy runs only from a program AppContainers may read"
)]
fn a_plugin_that_imports_sockets_is_not_compiled() {
    let folder = tempfile::tempdir().unwrap();
    let wasm = folder.path().join("sockets.wasm");
    let bytes = wat::parse_str(r#"(component (import "wasi:sockets/tcp@0.2.0" (instance)))"#);
    std::fs::write(&wasm, bytes.unwrap()).unwrap();
    let out = folder.path().join("sockets.cwasm");
    let (status, _, diagnostics) = precompile(&wasm, &out);
    assert_eq!(status.code(), Some(1), "{diagnostics}");
    assert!(
        diagnostics.contains("wasi:sockets/tcp@0.2.0"),
        "{diagnostics}"
    );
    assert!(!out.exists());
    assert_eq!(
        std::fs::read_dir(folder.path()).unwrap().count(),
        1,
        "no partial file is left"
    );
}

#[test]
#[ignore = "needs the test plugin: just test-plugin-host"]
fn precompiling_again_keeps_what_is_there() {
    let out = scratch().join("again.cwasm");
    let _ = std::fs::remove_file(&out);
    let (status, first, diagnostics) = precompile(&plugin(), &out);
    assert!(status.success(), "{diagnostics}");
    assert_eq!(first["compiled"], true);
    let (status, second, _) = precompile(&plugin(), &out);
    assert!(status.success());
    assert_eq!(second["compiled"], false);
    assert_eq!(first["source"], second["source"]);
    assert_eq!(first["size"], second["size"]);
}

#[tokio::test]
#[ignore = "needs the test plugin: just test-plugin-host"]
async fn a_changed_or_foreign_file_is_not_loaded() {
    let changed = scratch().join("changed.cwasm");
    let mut bytes = std::fs::read(compiled()).unwrap();
    let last = bytes.len() - 1;
    bytes[last] ^= 1;
    std::fs::write(&changed, bytes).unwrap();
    for component in [changed.as_path(), plugin().as_path()] {
        let mut host = Host::start(component, &[]).await;
        let id = host.invoke(LIFECYCLE_START, json!({"config": "ok"})).await;
        let reply = host.reply(id).await;
        assert!(crashed(&reply), "{reply:?}");
        let (status, _, stderr) = host.ended().await;
        assert_eq!(status.code(), Some(3), "{stderr}");
        assert!(stderr.contains("compile it again"), "{stderr}");
    }
}

#[tokio::test]
#[ignore = "needs the test plugin: just test-plugin-host"]
async fn a_plugin_starts_and_answers_its_exports() {
    let (mut host, reply) = started("ok", &[]).await;
    assert_eq!(reply, Ok(Value::Null));
    let id = host.invoke(TOOLS_LIST, Value::Null).await;
    assert_eq!(
        host.reply(id).await,
        Ok(json!([{"name": "echo", "description": "Says what it is given", "inputSchema": "{}"}]))
    );
    let args = json!({"account": "work", "name": "echo", "args": "{\"a\":1}"});
    let id = host.invoke(TOOLS_CALL, args).await;
    assert_eq!(host.reply(id).await, Ok(json!("work:{\"a\":1}")));
    let id = host
        .invoke(
            TOOLS_CALL,
            json!({"account": "work", "name": "nope", "args": "{}"}),
        )
        .await;
    let failed = host.reply(id).await.unwrap_err();
    assert_eq!(failed.code, ExportErrorCode::Failed);
    assert_eq!(failed.message, "no tool nope");
    let id = host
        .invoke(
            UI_MESSAGES_ON_MESSAGE,
            json!({"page": "main", "json": "{}"}),
        )
        .await;
    assert_eq!(host.reply(id).await, Ok(Value::Null));
    host.log_containing("message main {}").await;
    let id = host.invoke("tools.nothing", Value::Null).await;
    assert_eq!(
        host.reply(id).await.unwrap_err().code,
        ExportErrorCode::Unavailable
    );
    let id = host.invoke(LIFECYCLE_STOP, Value::Null).await;
    assert_eq!(host.reply(id).await, Ok(Value::Null));
    host.log_containing("stopping").await;
    let (status, _, stderr) = host.close().await;
    assert_eq!(status.code(), Some(0), "{stderr}");
}

#[tokio::test]
#[ignore = "needs the test plugin: just test-plugin-host"]
async fn start_runs_on_while_the_other_exports_are_answered() {
    let begun = Instant::now();
    let (mut host, reply) = started("follow", &[]).await;
    assert_eq!(reply, Ok(Value::Null));
    assert!(
        begun.elapsed() >= Duration::from_secs(2),
        "answered early, after two seconds"
    );
    host.log_containing("following").await;
    let subscription = host.subscriptions[0].clone();
    assert_eq!(subscription.events, vec!["accounts.changed".to_owned()]);
    for n in 0..3 {
        host.send(FromDaemon::Event(EventMessage {
            subscription: subscription.id,
            name: "accounts.changed".into(),
            account: Some("work".into()),
            json: format!("{{\"n\":{n}}}"),
        }))
        .await;
    }
    host.log_containing("{\"n\":2}").await;
    let id = host
        .invoke(
            TOOLS_CALL,
            json!({"account": "a", "name": "slow", "args": "{}"}),
        )
        .await;
    assert_eq!(host.reply(id).await, Ok(json!("slow")));
    host.send(FromDaemon::Unsubscribe(Unsubscribe {
        subscription: subscription.id,
        reason: Some(EndReason::Lagged),
    }))
    .await;
    host.log_containing("the subscription ended").await;
    let id = host
        .invoke(
            TOOLS_CALL,
            json!({"account": "a", "name": "echo", "args": "x"}),
        )
        .await;
    assert_eq!(
        host.reply(id).await,
        Ok(json!("a:x")),
        "the plugin runs on after start"
    );
    let (status, _, stderr) = host.close().await;
    assert_eq!(status.code(), Some(0), "{stderr}");
}

#[tokio::test]
#[ignore = "needs the test plugin: just test-plugin-host"]
async fn a_plugin_that_keeps_the_processor_is_stopped() {
    let begun = Instant::now();
    let (host, reply) = started("hog", &["--busy-limit-ms", "1000"]).await;
    assert!(crashed(&reply), "{reply:?}");
    assert!(begun.elapsed() < Duration::from_secs(5));
    let (status, _, stderr) = host.ended().await;
    assert_eq!(status.code(), Some(4), "{stderr}");
}

#[tokio::test]
#[ignore = "needs the test plugin: just test-plugin-host"]
async fn a_plugin_that_keeps_the_processor_after_starting_ends() {
    let (mut host, reply) = started("hog-late", &["--busy-limit-ms", "1000"]).await;
    assert_eq!(reply, Ok(Value::Null), "answered after two seconds");
    let line = host.log_containing("the plugin stopped").await;
    assert_eq!(line.level, LogLevel::Error);
    let (status, _, stderr) = host.ended().await;
    assert_eq!(status.code(), Some(4), "{stderr}");
}

#[tokio::test]
#[ignore = "needs the test plugin: just test-plugin-host"]
async fn work_that_lets_go_in_between_is_not_stopped() {
    let (mut host, reply) = started("yielding", &["--busy-limit-ms", "1000"]).await;
    assert_eq!(reply, Ok(Value::Null));
    host.log_containing("worked for three seconds").await;
    let id = host
        .invoke(
            TOOLS_CALL,
            json!({"account": "a", "name": "echo", "args": "x"}),
        )
        .await;
    assert_eq!(host.reply(id).await, Ok(json!("a:x")));
    let (status, _, stderr) = host.close().await;
    assert_eq!(status.code(), Some(0), "{stderr}");
}

#[tokio::test]
#[ignore = "needs the test plugin: just test-plugin-host"]
async fn a_plugin_gets_no_more_memory_than_it_may() {
    let (host, reply) = started("memory", &["--memory-mib", "64"]).await;
    assert!(crashed(&reply), "{reply:?}");
    let (status, _, stderr) = host.ended().await;
    assert_eq!(status.code(), Some(4), "{stderr}");
}

#[tokio::test]
#[ignore = "needs the test plugin: just test-plugin-host"]
async fn a_flood_of_calls_is_held_back() {
    let mut host = Host::start(compiled(), &[]).await;
    host.hold = true;
    let id = host
        .invoke(LIFECYCLE_START, json!({"config": "calls"}))
        .await;
    while host.held.len() < 64 {
        host.until(|message| matches!(message, FromPlugin::Call(_)).then_some(()))
            .await
            .unwrap();
    }
    tokio::time::sleep(Duration::from_millis(300)).await;
    host.hold = false;
    for call in std::mem::take(&mut host.held) {
        host.answer(&call, Ok(Value::Null)).await;
    }
    assert_eq!(host.reply(id).await, Ok(Value::Null));
    let line = host.log_containing("calls ok=").await;
    assert_eq!(line.message, "calls ok=64 limited=136 other=0");
    assert_eq!(host.most_open, 64);
    assert_eq!(host.calls, 64);
    let (status, _, stderr) = host.close().await;
    assert_eq!(status.code(), Some(0), "{stderr}");
}

#[tokio::test]
#[ignore = "needs the test plugin: just test-plugin-host"]
async fn bytes_go_whole_both_ways() {
    let mut host = Host::start(compiled(), &[]).await;
    host.hold = true;
    let id = host
        .invoke(LIFECYCLE_START, json!({"config": "bytes"}))
        .await;
    let mut stored = Value::Null;
    for _ in 0..3 {
        let call = host
            .until(|message| match message {
                FromPlugin::Call(call) => Some(call.clone()),
                _ => None,
            })
            .await
            .unwrap();
        let answer = match call.api.as_str() {
            "storage.writeFile" => {
                assert_eq!(call.params["path"], "data.bin");
                stored = call.params["bytes"].clone();
                Value::Null
            }
            "storage.readFile" => {
                assert_eq!(call.params, json!({"path": "data.bin"}));
                stored.clone()
            }
            "http.fetch" => {
                let request = &call.params["request"];
                assert_eq!(request["method"], "POST");
                assert_eq!(
                    request["headers"],
                    json!([["content-type", "application/octet-stream"]])
                );
                assert_eq!(request["body"], stored);
                json!({"status": 201, "headers": [["etag", "x"]], "body": request["body"]})
            }
            other => panic!("{other}"),
        };
        host.answer(&call, Ok(answer)).await;
    }
    host.held.clear();
    assert_eq!(host.reply(id).await, Ok(Value::Null));
    let line = host.log_containing("bytes ").await;
    assert_eq!(
        line.message,
        r#"bytes back=true status=201 headers=[("etag", "x")] body=true"#
    );
    assert_eq!(
        stored.as_str().map(str::len),
        Some(1_398_104),
        "base64 of a mebibyte"
    );
    assert!(
        host.logs
            .iter()
            .all(|line| !line.message.contains("converted one by one")),
        "the typed forms fit the plugin"
    );
    host.close().await;
}

#[tokio::test]
#[ignore = "needs the test plugin: just test-plugin-host"]
async fn a_flood_of_log_lines_is_cut() {
    let (mut host, reply) = started("logs", &[]).await;
    assert_eq!(reply, Ok(Value::Null));
    let id = host
        .invoke(UI_MESSAGES_ON_MESSAGE, json!({"page": "p", "json": "{}"}))
        .await;
    assert_eq!(host.reply(id).await, Ok(Value::Null));
    let dropped = host.log_containing("log lines were dropped").await;
    assert_eq!(dropped.level, LogLevel::Warn);
    let lines = host
        .logs
        .iter()
        .filter(|line| line.message.starts_with("line "))
        .count();
    assert!((200..=400).contains(&lines), "{lines} lines came through");
    let (status, _, stderr) = host.close().await;
    assert_eq!(status.code(), Some(0), "{stderr}");
}

#[tokio::test]
#[ignore = "needs the test plugin: just test-plugin-host"]
async fn standard_output_and_error_go_to_the_log() {
    let (mut host, reply) = started("stdout", &[]).await;
    assert_eq!(reply, Ok(Value::Null));
    assert_eq!(
        host.log_containing("to standard output").await.level,
        LogLevel::Info
    );
    assert_eq!(
        host.log_containing("to standard error").await.level,
        LogLevel::Warn
    );
    host.close().await;
}

#[tokio::test]
#[ignore = "needs the test plugin: just test-plugin-host"]
async fn wasi_gives_no_files_and_no_environment() {
    let (mut host, reply) = started("wasi", &[]).await;
    assert_eq!(reply, Ok(Value::Null));
    let line = host.log_containing("wasi ").await;
    assert_eq!(
        line.message,
        "wasi file=false root=false here=false variables=0 arguments=0 time=true"
    );
    host.close().await;
}

#[tokio::test]
#[ignore = "needs the test plugin: just test-plugin-host"]
async fn a_failing_start_is_told_and_a_late_one_ends_the_plugin() {
    let (host, reply) = started("fail", &[]).await;
    let error = reply.unwrap_err();
    assert_eq!(error.code, ExportErrorCode::Failed);
    assert_eq!(error.message, "refused to start");
    host.close().await;
    let (mut host, reply) = started("fail-late", &[]).await;
    assert_eq!(reply, Ok(Value::Null));
    let line = host.log_containing("start failed: gave up").await;
    assert_eq!(line.level, LogLevel::Error);
    let (status, _, stderr) = host.ended().await;
    assert_eq!(status.code(), Some(4), "{stderr}");
}

#[tokio::test]
#[ignore = "needs the test plugin: just test-plugin-host"]
async fn a_crashing_plugin_leaves_the_others_alone() {
    let (mut calm, reply) = started("follow", &[]).await;
    assert_eq!(reply, Ok(Value::Null));
    let (crashing, reply) = started("panic", &[]).await;
    assert!(crashed(&reply), "{reply:?}");
    let (status, _, _) = crashing.ended().await;
    assert_eq!(status.code(), Some(4));
    let (hog, _) = started("hog", &["--busy-limit-ms", "1000"]).await;
    hog.ended().await;
    let id = calm
        .invoke(
            TOOLS_CALL,
            json!({"account": "a", "name": "echo", "args": "x"}),
        )
        .await;
    assert_eq!(calm.reply(id).await, Ok(json!("a:x")));
    calm.close().await;
}

/// Measures startup time and memory; `docs/plugin-host.md`〈測試〉 has the command. More plugins
/// can be named in `CM_PLUGIN_HOST_MEASURE`, separated by `:`. "Ready" is the first answer to an
/// invoke, which comes once the plugin is instantiated.
#[tokio::test]
#[ignore = "a measurement, run alone"]
async fn startup_time_and_memory() {
    let mut plugins = vec![plugin()];
    if let Some(more) = std::env::var_os("CM_PLUGIN_HOST_MEASURE") {
        plugins.extend(std::env::split_paths(&more));
    }
    for wasm in plugins {
        let out = scratch().join("measured.cwasm");
        let _ = std::fs::remove_file(&out);
        let begun = Instant::now();
        let (compiled, compiler_memory) = measured_precompile(&wasm, &out);
        let compiling = begun.elapsed();
        let mut runs = Vec::new();
        for _ in 0..5 {
            let begun = Instant::now();
            let mut host = Host::start(&out, &[]).await;
            let hello = begun.elapsed();
            let id = host.invoke(TOOLS_LIST, Value::Null).await;
            let _ = host.reply(id).await;
            let ready = begun.elapsed();
            let resident = resident_memory(host.pid().unwrap());
            runs.push((ready, hello, resident));
            host.close().await;
        }
        runs.sort();
        let (ready, hello, resident) = runs[runs.len() / 2];
        println!(
            "{}: wasm {} KiB, cwasm {} KiB; precompile {} ms, at most {} MiB resident; \
             hello after {:.1} ms, ready after {:.1} ms, {} MiB resident when ready (median of 5)",
            wasm.display(),
            std::fs::metadata(&wasm).unwrap().len() >> 10,
            compiled >> 10,
            compiling.as_millis(),
            compiler_memory >> 20,
            hello.as_secs_f64() * 1000.0,
            ready.as_secs_f64() * 1000.0,
            resident >> 20,
        );
    }
}

/// `precompile` under `/usr/bin/time -l`: the `.cwasm`'s size and the most memory it took.
fn measured_precompile(wasm: &std::path::Path, out: &std::path::Path) -> (u64, u64) {
    let output = std::process::Command::new("/usr/bin/time")
        .arg("-l")
        .arg(support::host_program())
        .arg("precompile")
        .arg(wasm)
        .arg(out)
        .output()
        .unwrap();
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(output.status.success(), "{stderr}");
    let summary: Value = serde_json::from_slice(&output.stdout).unwrap();
    let peak = stderr
        .lines()
        .find(|line| line.ends_with("maximum resident set size"))
        .and_then(|line| line.split_whitespace().next()?.parse().ok())
        .unwrap_or(0);
    (summary["size"].as_u64().unwrap(), peak)
}

fn resident_memory(pid: u32) -> u64 {
    let output = std::process::Command::new("ps")
        .args(["-o", "rss=", "-p", &pid.to_string()])
        .output()
        .unwrap();
    let kib: u64 = String::from_utf8_lossy(&output.stdout)
        .trim()
        .parse()
        .unwrap_or(0);
    kib << 10
}
