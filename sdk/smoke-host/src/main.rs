//! Runs a plugin against a pretend app that a scenario scripts, then checks what the plugin did.
//! For the SDK's tests: it is not the app's plugin host, though it follows the same rules.
//!
//!     smoke-host --api <api.json> --manifest <cm-plugin.json> --scenario <smoke.json> <plugin.wasm>

mod convert;
mod daemon;
mod host;
mod scenario;
mod world;

use std::pin::pin;
use std::process::ExitCode;
use std::sync::Arc;
use std::time::{Duration, Instant};

use serde_json::Value;
use wasmtime::component::{Accessor, Component, Linker};
use wasmtime::error::Context as _;
use wasmtime::{Config, Engine, Result, Store, bail};

use convert::Api;
use host::{HostSide, State};
use scenario::{Run, Scenario};

/// How long a plugin has to end `start` on its own once `stop` has returned. After that its
/// sleeps end and its event streams close, as when the app ends the plugin.
const AT_STOP: Duration = Duration::from_secs(1);
/// How long `start` then has to end.
const AFTER_STOP: Duration = Duration::from_secs(5);
/// How long a run may take in all.
const RUN: Duration = Duration::from_secs(60);

#[tokio::main(flavor = "current_thread")]
async fn main() -> ExitCode {
    match smoke().await {
        Ok(true) => ExitCode::SUCCESS,
        Ok(false) => ExitCode::FAILURE,
        Err(error) => {
            eprintln!("smoke-host: {error:?}");
            ExitCode::from(2)
        }
    }
}

struct Args {
    api: String,
    manifest: String,
    scenario: String,
    component: String,
}

fn args() -> Result<Args> {
    let mut args = std::env::args().skip(1);
    let (mut api, mut manifest, mut scenario, mut component) = (None, None, None, None);
    while let Some(arg) = args.next() {
        match arg.as_str() {
            "--api" => api = args.next(),
            "--manifest" => manifest = args.next(),
            "--scenario" => scenario = args.next(),
            _ if component.is_none() && !arg.starts_with("--") => component = Some(arg),
            _ => bail!(
                "usage: smoke-host --api <api.json> --manifest <cm-plugin.json> --scenario <smoke.json> <plugin.wasm>"
            ),
        }
    }
    let missing = || "usage: smoke-host --api <api.json> --manifest <cm-plugin.json> --scenario <smoke.json> <plugin.wasm>";
    Ok(Args {
        api: api.context(missing())?,
        manifest: manifest.context(missing())?,
        scenario: scenario.context(missing())?,
        component: component.context(missing())?,
    })
}

fn read_json(path: &str) -> Result<Value> {
    let bytes = std::fs::read(path).with_context(|| format!("read {path}"))?;
    serde_json::from_slice(&bytes).with_context(|| format!("{path} is not JSON"))
}

async fn smoke() -> Result<bool> {
    let args = args()?;
    let api = Arc::new(Api(read_json(&args.api)?));
    let scenario = Arc::new(Scenario::read(
        &api,
        &read_json(&args.manifest)?,
        &read_json(&args.scenario)?,
    )?);
    let mut config = Config::new();
    config.wasm_component_model_async(true);
    config.concurrency_support(true);
    let engine = Engine::new(&config)?;
    let bytes =
        std::fs::read(&args.component).with_context(|| format!("read {}", args.component))?;
    let compiling = Instant::now();
    let component = Component::new(&engine, &bytes).context("compile the component")?;
    println!(
        "{} {} ({}): {} KiB, compiled in {} ms",
        scenario.plugin,
        scenario.version,
        scenario.kind,
        bytes.len() / 1024,
        compiling.elapsed().as_millis()
    );

    let world = world::check(&engine, &component, &scenario.kind);
    let wasi: Vec<&str> = world.wasi.iter().map(String::as_str).collect();
    let wasi = if wasi.is_empty() {
        "no WASI".to_owned()
    } else {
        wasi.join(", ")
    };
    let exports: Vec<&str> = world
        .exports
        .iter()
        .map(|name| name.trim_start_matches("claude-manager:plugin/"))
        .collect();
    println!(
        "  world   imports {} interfaces of the plugin API and {wasi}; exports {}",
        world.api,
        exports.join(", ")
    );
    for problem in &world.problems {
        println!("  FAIL    {problem}");
    }
    if !world.problems.is_empty() {
        println!("\nFAIL: the app would not load this plugin");
        return Ok(false);
    }
    let mut passed = true;

    for (index, run) in scenario.runs.iter().enumerate() {
        println!(
            "\nrun {}/{}: {} ({})",
            index + 1,
            scenario.runs.len(),
            run.name,
            run.language
        );
        let outcome = run_once(&engine, &component, &api, &scenario, run).await?;
        passed &= report(run, &outcome);
    }
    println!("\n{}", if passed { "PASS" } else { "FAIL" });
    Ok(passed)
}

#[derive(Default)]
struct Ran {
    /// What `start` returned; `None` when it did not end.
    started: Option<Result<(), String>>,
    stopped: bool,
    /// `start` ended without its sleeps or event streams being ended for it.
    ended_at_stop: bool,
}

struct Outcome {
    ran: Ran,
    trap: Option<String>,
    state: State,
}

async fn run_once(
    engine: &Engine,
    component: &Component,
    api: &Arc<Api>,
    scenario: &Arc<Scenario>,
    run: &Run,
) -> Result<Outcome> {
    let mut linker = Linker::new(engine);
    daemon::link_unavailable(&mut linker, engine, component)?;
    linker.allow_shadowing(true);
    wasmtime_wasi::p3::cli::add_to_linker(&mut linker)?;
    wasmtime_wasi::p3::clocks::add_to_linker(&mut linker)?;
    host::link(&mut linker)?;
    daemon::link(&mut linker, api)?;

    let state = State::new(api.clone(), scenario.clone(), run);
    let stop = state.stop.clone();
    let mut store = Store::new(engine, state);
    store.limiter(|state| &mut state.limits);
    let instance = linker
        .instantiate_async(&mut store, component)
        .await
        .context("instantiate")?;
    let plugin = HostSide::new(&mut store, &instance).context("the plugin's exports")?;
    let lifecycle = plugin.claude_manager_plugin_lifecycle();
    let pages = plugin.claude_manager_plugin_ui_messages();
    let config = scenario.config(run);

    let ran = store.run_concurrent(async |accessor| -> Result<Ran> {
        accessor.with(|mut access| access.get().last_call = Instant::now());
        let mut start = pin!(lifecycle.call_start(accessor, config));
        let mut started = None;
        let mut messages = run.page_messages.iter();
        // A start may end and leave the plugin running: the scenario goes on all the same.
        loop {
            let idle_matters = run.stop_when_idle || messages.len() > 0;
            tokio::select! {
                result = &mut start, if started.is_none() => {
                    started = Some(result?);
                    if matches!(started, Some(Err(_))) {
                        return Ok(Ran { started, ..Ran::default() });
                    }
                }
                () = stop.notified() => break,
                () = idle(accessor), if idle_matters => match messages.next() {
                    Some((page, message)) => pages.call_on_message(accessor, page.clone(), message.to_string()).await?,
                    None => break,
                },
            }
        }
        lifecycle.call_stop(accessor).await?;
        let mut ended_at_stop = started.is_some();
        if started.is_none()
            && let Ok(result) = tokio::time::timeout(AT_STOP, &mut start).await
        {
            started = Some(result?);
            ended_at_stop = true;
        }
        accessor.with(|mut access| {
            let state = access.get();
            state.close_subscriptions();
            state.stopped.send_replace(true);
        });
        if started.is_none()
            && let Ok(result) = tokio::time::timeout(AFTER_STOP, &mut start).await
        {
            started = Some(result?);
        }
        Ok(Ran { started, stopped: true, ended_at_stop })
    });
    let (ran, trap) = match tokio::time::timeout(RUN, ran).await {
        Ok(Ok(Ok(ran))) => (ran, None),
        Ok(Ok(Err(error)) | Err(error)) => (Ran::default(), Some(format!("{error:?}"))),
        Err(_) => (
            Ran::default(),
            Some(format!("the run took longer than {} s", RUN.as_secs())),
        ),
    };
    Ok(Outcome {
        ran,
        trap,
        state: store.into_data(),
    })
}

/// How long a plugin that calls nothing counts as idle.
const QUIET: Duration = Duration::from_millis(300);

/// Returns once the plugin has called nothing for a moment.
async fn idle(accessor: &Accessor<State>) {
    loop {
        tokio::time::sleep(QUIET / 6).await;
        if accessor.with(|mut access| access.get().last_call.elapsed()) >= QUIET {
            return;
        }
    }
}

fn report(run: &Run, outcome: &Outcome) -> bool {
    let state = &outcome.state;
    let mut passed = true;
    let mut check = |ok: bool, what: String| {
        println!("  {}  {what}", if ok { "ok  " } else { "FAIL" });
        passed &= ok;
    };
    let calls: Vec<String> = state
        .calls
        .iter()
        .map(|(name, count)| format!("{name} ×{count}"))
        .collect();
    println!("  calls   {}", calls.join(", "));
    println!(
        "  clock   {} min of the plugin's time",
        (state.now_ms - state.scenario.start_ms) / 60_000
    );
    let cut_short = state
        .sleeps_cut_short
        .load(std::sync::atomic::Ordering::Relaxed);
    if cut_short > 0 {
        println!("  stop    ended {cut_short} sleep(s) of the plugin at once");
    }
    if let Some(trap) = &outcome.trap {
        check(
            false,
            format!("the plugin trapped or the run failed: {trap}"),
        );
    }
    let ran = &outcome.ran;
    match &ran.started {
        Some(Ok(())) if ran.ended_at_stop => check(true, "start returned ok".into()),
        Some(Ok(())) => check(
            false,
            "start returned ok, but only once its sleeps ended and its event streams closed: \
             end waits when stop comes, as the SDK's clock and events do"
                .into(),
        ),
        Some(Err(error)) => check(false, format!("start returned err({error:?})")),
        None if outcome.trap.is_none() => check(
            false,
            format!(
                "start did not return within {} s of stop",
                (AT_STOP + AFTER_STOP).as_secs()
            ),
        ),
        None => {}
    }
    if outcome.trap.is_none() && !matches!(ran.started, Some(Err(_))) {
        check(ran.stopped, "stop returned".into());
    }
    let errors: Vec<&String> = state
        .logs
        .iter()
        .filter(|(level, _)| matches!(level, host::claude_manager::plugin::log::Level::Error))
        .map(|(_, line)| line)
        .collect();
    if !run.expect.errors_allowed {
        check(
            errors.is_empty(),
            format!("no errors in the log ({} found)", errors.len()),
        );
    }
    if let Some(wanted) = &run.expect.notifications {
        let same = wanted == &state.notifications;
        check(same, format!("{} notifications as expected", wanted.len()));
        if !same {
            for (title, body) in wanted {
                println!("          wanted  {title} | {body}");
            }
        }
    }
    for line in &run.expect.logs {
        check(
            state
                .logs
                .iter()
                .any(|(_, logged)| logged.contains(line.as_str())),
            format!("log has {line:?}"),
        );
    }
    for (key, wanted) in &run.expect.storage {
        let kept = state.storage.get(key);
        check(
            kept == wanted.as_ref(),
            format!("storage {key} = {wanted:?} (is {kept:?})"),
        );
    }
    for (page, wanted) in &run.expect.posts {
        let posted = state
            .posts
            .iter()
            .any(|(to, json)| to == page && contains(json, wanted));
        check(posted, format!("posted to page {page}: {wanted}"));
    }
    passed
}

fn contains(value: &Value, pattern: &Value) -> bool {
    match (value, pattern) {
        (Value::Object(value), Value::Object(pattern)) => pattern
            .iter()
            .all(|(key, pattern)| value.get(key).is_some_and(|value| contains(value, pattern))),
        (Value::Array(value), Value::Array(pattern)) => pattern
            .iter()
            .all(|pattern| value.iter().any(|value| contains(value, pattern))),
        _ => value == pattern,
    }
}
