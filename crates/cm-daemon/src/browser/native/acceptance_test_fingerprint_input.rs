//! Optional native input hold for the private, ignored acceptance fixture.

use super::super::super::runtime_cdp::Cdp;
use super::super::Result;
use super::super::protocol::{Config, ensure};
use cm_model::InstanceId;
use serde_json::{Value, json};
use std::io;
use std::path::PathBuf;
use std::sync::{
    Arc, Mutex,
    atomic::{AtomicBool, Ordering},
};
use std::time::Duration;

#[path = "acceptance_test_fingerprint_input_files.rs"]
mod files;
#[path = "acceptance_test_fingerprint_input_fixture.rs"]
mod fixture;

#[derive(Clone)]
struct Writer {
    root: PathBuf,
    name: String,
    closed: Arc<AtomicBool>,
    gate: Arc<Mutex<()>>,
}

impl Writer {
    async fn write(&self, value: Value, terminal: bool) -> Result<()> {
        if terminal {
            self.closed.store(true, Ordering::SeqCst);
        }
        let writer = self.clone();
        tokio::task::spawn_blocking(move || {
            let _guard = writer
                .gate
                .lock()
                .map_err(|_| io::Error::other("native input writer unavailable"))?;
            if terminal || !writer.closed.load(Ordering::SeqCst) {
                files::write(&writer.root, &writer.name, &value)?;
            }
            Ok::<_, Box<dyn std::error::Error + Send + Sync>>(())
        })
        .await??;
        Ok(())
    }
}

async fn control(
    root: PathBuf,
    account: InstanceId,
    phase: u8,
    last: u64,
) -> Result<Option<files::Control>> {
    tokio::task::spawn_blocking(move || files::control(&root, account, phase, last)).await?
}

fn state(account: InstanceId, phase: u8, stage: &str, timeout: u64) -> Value {
    json!({"version":1,"account":account,"phase":phase,"state":stage,
        "timeoutSeconds":timeout,"observedAt":jiff::Timestamp::now().to_string(),
        "acceptancePassed":false,"requiresIndependentNativeReview":true})
}

async fn drive(
    cdp: &mut Cdp,
    config: &Config,
    account: InstanceId,
    session: &str,
    target: &str,
    budget: u64,
    writer: &Writer,
) -> Result<Value> {
    let phase = 1;
    let mut fixture = fixture::setup(cdp, config, account, session, target).await?;
    let started = tokio::time::Instant::now();
    let mut last = 0;
    let mut commands = Vec::new();
    loop {
        let sample = fixture::sample(cdp, &mut fixture, session, target).await?;
        let mut observed = state(account, phase, "waiting-for-native-input", budget);
        observed["elapsedMs"] = json!(started.elapsed().as_millis());
        observed["sample"] = sample;
        observed["controlAcks"] = json!(commands);
        writer.write(observed.clone(), false).await?;
        if let Some(command) = control(config.output.clone(), account, phase, last).await? {
            ensure(commands.len() < 128, "native input command bound exceeded")?;
            last = command.id;
            match command.op.as_str() {
                "resize" => {
                    cdp.call(
                        "Browser.setWindowBounds",
                        json!({"windowId":fixture.window_id,
                        "bounds":{"windowState":"normal"}}),
                        None,
                    )
                    .await?;
                    tokio::time::timeout(Duration::from_secs(15), async {
                        loop {
                            let bounds = cdp
                                .call(
                                    "Browser.getWindowBounds",
                                    json!({"windowId":fixture.window_id}),
                                    None,
                                )
                                .await?;
                            if bounds["bounds"]["windowState"] == "normal" {
                                return Ok::<_, Box<dyn std::error::Error + Send + Sync>>(());
                            }
                            tokio::time::sleep(Duration::from_millis(100)).await;
                        }
                    })
                    .await??;
                    let mut bounds = json!({"width":command.width,"height":command.height});
                    if let (Some(left), Some(top)) = (command.left, command.top) {
                        bounds["left"] = json!(left);
                        bounds["top"] = json!(top);
                    }
                    cdp.call(
                        "Browser.setWindowBounds",
                        json!({"windowId":fixture.window_id,
                        "bounds":bounds}),
                        None,
                    )
                    .await?;
                }
                "snapshot" | "finish" => fixture::refresh(cdp, &fixture, session).await?,
                _ => return Err(io::Error::other("unsupported native input control").into()),
            }
            commands.push(json!({"id":command.id,"op":command.op,"acknowledged":true,
                "width":command.width,"height":command.height,"left":command.left,"top":command.top}));
            if command.op == "finish" {
                observed["sample"] = fixture::sample(cdp, &mut fixture, session, target).await?;
                observed["state"] = json!("finished-pending-cleanup");
                observed["controlAcks"] = json!(commands);
                observed["finishRequested"] = json!(true);
                writer.write(observed.clone(), false).await?;
                fixture::cleanup(cdp, fixture, session).await?;
                observed["state"] = json!("finished");
                observed["fixtureCleaned"] = json!(true);
                observed["acceptancePassed"] = json!(false);
                return Ok(observed);
            }
        }
        tokio::time::sleep(Duration::from_millis(500)).await;
    }
}

pub(super) async fn run(
    cdp: &mut Cdp,
    config: &Config,
    account: InstanceId,
    phase: u8,
    session: &str,
    target: &str,
) -> Result<()> {
    if phase != 1 {
        return Ok(());
    }
    let output = config.output.clone();
    let Some(request) = tokio::task::spawn_blocking(move || files::request(&output)).await?? else {
        return Ok(());
    };
    let name = format!("native-input-{account}-1.json");
    let output = config.output.clone();
    let existing_name = name.clone();
    ensure(
        tokio::task::spawn_blocking(move || files::read(&output, &existing_name))
            .await??
            .is_none(),
        "native input hold already ran for this account and phase",
    )?;
    let budget = request.timeout_seconds.min(900);
    let writer = Writer {
        root: config.output.clone(),
        name,
        closed: Arc::new(AtomicBool::new(false)),
        gate: Arc::new(Mutex::new(())),
    };
    let mut initial = state(account, phase, "preparing", budget);
    initial["requestedTimeoutSeconds"] = json!(request.timeout_seconds);
    writer.write(initial, false).await?;
    let outcome = tokio::time::timeout(
        Duration::from_secs(budget),
        drive(cdp, config, account, session, target, budget, &writer),
    )
    .await;
    let outcome: Result<Value> = match outcome {
        Ok(result) => result,
        Err(_) => Err(io::Error::new(
            io::ErrorKind::TimedOut,
            "native input hold exceeded its explicit deadline",
        )
        .into()),
    };
    match outcome {
        Ok(value) => writer.write(value, true).await,
        Err(error) => {
            writer.closed.store(true, Ordering::SeqCst);
            let root = config.output.clone();
            let name = writer.name.clone();
            let latest = tokio::task::spawn_blocking(move || files::read(&root, &name)).await;
            let mut value = latest
                .ok()
                .and_then(|value| value.ok())
                .flatten()
                .and_then(|bytes| serde_json::from_slice::<Value>(&bytes).ok())
                .unwrap_or_else(|| state(account, phase, "failed", budget));
            value["state"] = json!("failed");
            value["error"] = json!(error.to_string().chars().take(512).collect::<String>());
            value["acceptancePassed"] = json!(false);
            value["fixtureCleanupByParentRequired"] = json!(true);
            let _saved = writer.write(value, true).await;
            Err(error)
        }
    }
}
