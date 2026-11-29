use std::io;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

use cm_netstack::NetStack;
use cm_proto::{ApiError, BrowserUnavailableReason};
use cm_runtime_service::protocol::Event;
use cm_runtime_service::windows::InstalledRelease;
use cm_runtime_service::windows::client::Connection;
use serde_json::json;
use tokio::io::WriteHalf;
use tokio::net::windows::named_pipe::NamedPipeServer;
use tokio::sync::Mutex;
use tokio::task::JoinHandle;
use tokio::time::timeout;
use tokio_util::sync::CancellationToken;
use url::Url;

use super::bundle::Bundle;
use super::process::{BrowserChild, Preparation, start_detached};
use super::{memory, profile_diagnostics};
use crate::browser::control::{read, write};
use crate::browser::exit_report::{self, Ended, Status, StopWhy};
use crate::browser::local_services::{PolicyControl, read_control_frames};
use crate::browser::runtime::{Launch, LaunchFailure, Session};
use crate::browser::{broker, core_check, memory_watch};

/// The browser writes its profile and cookies while closing, so it gets longer than a signal.
const CLOSE_LIMIT: Duration = Duration::from_secs(15);
const STARTUP_LIMIT: Duration = Duration::from_secs(90);
const CLOSE_COMMAND: &[u8] = br#"{"v":1,"op":"close"}"#;
pub(in crate::browser) async fn availability() -> Result<(), BrowserUnavailableReason> {
    load().await?;
    isolate().await
}

/// The service cuts the core's direct network and proves it; without that the core never starts.
pub(super) async fn isolate() -> Result<(), BrowserUnavailableReason> {
    let outcome = async {
        let release = tokio::task::spawn_blocking(InstalledRelease::control_current)
            .await
            .map_err(io::Error::other)??;
        Connection::connect(&release).await?.prepare_browser().await
    }
    .await;
    match outcome {
        Ok(Event::BrowserIsolated) => Ok(()),
        Ok(event) => {
            tracing::warn!(?event, "the service did not isolate the browser");
            Err(BrowserUnavailableReason::IsolationUnavailable)
        }
        Err(error) => {
            tracing::warn!(%error, "could not ask the service to isolate the browser");
            Err(BrowserUnavailableReason::IsolationUnavailable)
        }
    }
}

pub(in crate::browser) async fn launch(launch: Launch) -> Result<Box<dyn Session>, LaunchFailure> {
    availability().await?;
    launch_bundle(launch, load().await?).await
}

async fn load() -> Result<Arc<Bundle>, BrowserUnavailableReason> {
    let bundle = tokio::task::spawn_blocking(Bundle::installed)
        .await
        .map_err(|_| BrowserUnavailableReason::CoreInvalid)?;
    match bundle {
        Ok(bundle) => {
            core_check::note_pass();
            Ok(Arc::new(bundle))
        }
        Err(error) => {
            core_check::note_failure(&error);
            Err(if error.kind() == io::ErrorKind::NotFound {
                BrowserUnavailableReason::CoreMissing
            } else {
                BrowserUnavailableReason::CoreInvalid
            })
        }
    }
}

/// The installed core checked afresh, for a feedback report.
pub(in crate::browser) async fn core_summary() -> serde_json::Value {
    let result = tokio::task::spawn_blocking(|| Bundle::installed().map(|_| ()))
        .await
        .unwrap_or_else(|error| Err(io::Error::other(error)));
    core_check::summary(&result)
}

pub(super) async fn launch_bundle(
    launch: Launch,
    bundle: Arc<Bundle>,
) -> Result<Box<dyn Session>, LaunchFailure> {
    launch.validate_fingerprint(bundle.fingerprint_algorithm)?;
    let stop = CancellationToken::new();
    let supports_local_services = bundle.local_services.verified();
    let local = match &launch.local {
        Some(local) => local
            .service
            .prepare_core(launch.instance.id, bundle.local_services, stop.clone())
            .await
            .map_err(|_| BrowserUnavailableReason::IsolationUnavailable)?,
        None => None,
    };
    let access = match (&local, &launch.local) {
        (Some(core), Some(local)) => Some(core.access(local.guest.clone())),
        _ => None,
    };
    let policy = local.as_ref().map(|_| Arc::new(PolicyControl::default()));
    let configuration = launch.configuration_with_crypto(
        local.as_ref().map(|core| &core.snapshot),
        bundle.profile_crypto,
        bundle.lan_access,
    )?;
    let vocabulary = if bundle.lan_access {
        broker::Vocabulary::Lan
    } else {
        broker::Vocabulary::Original
    };
    let encryption_version = launch.identity.encryption_version;
    let supports_profile_crypto = bundle.profile_crypto;
    let supports_profile_rekey = bundle.profile_rekey;
    let supports_devtools = bundle.devtools;
    let unavailable = |error: io::Error| {
        tracing::warn!(%error, "native browser spawn failed");
        BrowserUnavailableReason::IsolationUnavailable
    };
    let (control, control_child) = cm_platform::private_pipe().await.map_err(unavailable)?;
    let (network, network_child) = cm_platform::private_pipe().await.map_err(unavailable)?;
    let main = start_detached(
        bundle,
        launch.profile.clone(),
        control_child,
        network_child,
        Preparation::CreateProfile,
    )
    .await
    .map_err(unavailable)?;
    let main = Arc::new(main);
    let (mut reader, writer) = tokio::io::split(control);
    let (network_reader, network_writer) = tokio::io::split(network);
    let alive = Arc::new(AtomicBool::new(true));
    // Set before the daemon closes the browser, so its exit is not reported as unexpected.
    let closing = Arc::new(AtomicBool::new(false));
    let (memory_reporter, memory) = memory_watch::reports();
    let memory_closed = memory.closed_flag();
    let why = StopWhy::default();
    let mut session = WindowsSession {
        control: Arc::new(Mutex::new(writer)),
        main: Arc::clone(&main),
        stop: stop.clone(),
        alive: alive.clone(),
        closing: closing.clone(),
        network: Arc::clone(&launch.network),
        tasks: Vec::new(),
        devtools: None,
        memory,
    };
    let account = launch.instance.id;
    let network_stop = stop.clone();
    let network_why = why.clone();
    session.tasks.push(tokio::spawn(async move {
        let result = if let Some(access) = access {
            broker::serve_endpoint_with_local(account, network_reader, network_writer, launch.network,
                Some(access), vocabulary, network_stop.clone()).await
        } else {
            broker::serve_endpoint(account, network_reader, network_writer, launch.network,
                vocabulary, network_stop.clone()).await
        };
        match result {
            Ok(report) => {
                tracing::debug!(account = %report.account, requests = report.requests, "browser network endpoint closed");
                network_why.record("the browser's network endpoint closed");
            }
            Err(error) => {
                tracing::debug!(%error, "browser network endpoint failed");
                network_why.record(format!("the browser's network endpoint failed: {error}"));
            }
        }
        network_stop.cancel();
        Ok(())
    }));
    let ready = async {
        write(&mut *session.control.lock().await, &configuration).await?;
        if supports_profile_crypto {
            let encryption = read(&mut reader).await?;
            profile_diagnostics::record(&encryption);
            if encryption
                != json!({"v":1,"event":"encryption_ready","profile_crypto":1,"profile_rekey":u8::from(supports_profile_rekey),"encryption_version":encryption_version,"format":1})
            {
                return Err(io::Error::other("browser encryption was not acknowledged"));
            }
        }
        let frame = read(&mut reader).await?;
        profile_diagnostics::record(&frame);
        let mut expected = json!({"v":1,"event":"ready"});
        if supports_local_services {
            expected["local_services"] = json!(1);
        }
        if supports_devtools {
            expected["devtools"] = json!(1);
            let (hub, outgoing) = crate::browser::devtools::Hub::new(stop.clone());
            session
                .tasks
                .push(tokio::spawn(crate::browser::devtools::write_frames(
                    Arc::clone(&hub),
                    outgoing,
                    Arc::clone(&session.control),
                )));
            session.devtools = Some(hub);
        }
        if frame != expected {
            return Err(io::Error::other("browser startup was not acknowledged"));
        }
        Ok::<_, io::Error>(())
    };
    let outcome = tokio::select! {
        biased;
        () = stop.cancelled() => Ok(Err(io::Error::other("browser channel closed during startup"))),
        outcome = timeout(STARTUP_LIMIT, ready) => outcome,
    };
    if !matches!(outcome, Ok(Ok(()))) || stop.is_cancelled() || !session.network.has_proxy() {
        profile_diagnostics::after_failure(&mut reader).await;
        let retained = session
            .close()
            .await
            .is_err()
            .then(|| Box::new(session) as Box<dyn Session>);
        return Err(LaunchFailure {
            reason: BrowserUnavailableReason::IsolationUnavailable,
            retained,
        });
    }
    if let (Some(core), Some(policy)) = (local, policy.clone()) {
        let writer = Arc::clone(&session.control);
        let stop = stop.clone();
        let why = why.clone();
        session.tasks.push(tokio::spawn(async move {
            let result = policy.run(core, writer, stop.clone()).await;
            match &result {
                Ok(()) => why.record("the local services policy ended"),
                Err(error) => why.record(format!("the local services policy failed: {error}")),
            }
            stop.cancel();
            result
        }));
    }
    session.tasks.push(tokio::spawn(memory_watch::watch(
        account,
        memory_watch::limit(),
        memory::Watched::new(session.main.id()),
        stop.clone(),
        memory_reporter,
    )));
    let monitor_devtools = session.devtools.clone();
    let monitor_stop = stop.clone();
    let monitor_closing = Arc::clone(&closing);
    let monitor_main = Arc::clone(&session.main);
    let monitor_network = Arc::clone(&session.network);
    let monitor_control = Arc::clone(&session.control);
    session.tasks.push(tokio::spawn(async move {
        let reading = read_control_frames(reader, monitor_devtools.clone(), policy);
        tokio::pin!(reading);
        let cause = loop {
            tokio::select! {
                biased;
                () = monitor_stop.cancelled() => break Ended::Stopped,
                result = &mut reading => { let _ = result; break Ended::ControlClosed; },

                () = tokio::time::sleep(Duration::from_millis(200)) => {
                    if !monitor_network.has_proxy() {
                        break Ended::ProxyLost;
                    }
                    if !matches!(monitor_main.try_wait(), Ok(None)) {
                        break Ended::Exited;
                    }
                }
            }
        };
        let cause = if monitor_closing.load(Ordering::Acquire) {
            Ended::Asked
        } else {
            cause
        };
        if memory_closed.load(Ordering::Acquire) {
            why.record("it went over its memory limit");
        }
        let status = exit_report::settle(cause, || {
            monitor_main
                .try_wait()
                .ok()
                .flatten()
                .map(|exit| Status::Code(exit.code().unwrap_or(-1)))
        })
        .await;
        exit_report::log(account, cause, status, &why);
        if let Some(hub) = &monitor_devtools {
            hub.close();
        }
        alive.store(false, Ordering::Release);
        monitor_stop.cancel();
        finish(&monitor_main, &monitor_control).await
    }));
    Ok(Box::new(session))
}

struct WindowsSession {
    closing: Arc<AtomicBool>,
    control: Arc<Mutex<WriteHalf<NamedPipeServer>>>,
    main: Arc<BrowserChild>,
    stop: CancellationToken,
    alive: Arc<AtomicBool>,
    network: Arc<NetStack>,
    tasks: Vec<JoinHandle<io::Result<()>>>,
    devtools: Option<Arc<crate::browser::devtools::Hub>>,
    memory: memory_watch::Reports,
}

impl Drop for WindowsSession {
    fn drop(&mut self) {
        self.closing.store(true, Ordering::Release);
        self.stop.cancel();
        self.main.terminate();
    }
}

#[async_trait::async_trait]
impl Session for WindowsSession {
    fn devtools(&self) -> Option<Arc<crate::browser::devtools::Hub>> {
        self.devtools.clone()
    }

    fn closed_reason(&self) -> Option<ApiError> {
        self.memory.closed_reason()
    }

    fn take_memory_notices(&mut self) -> Option<tokio::sync::mpsc::Receiver<cm_proto::NoticeCode>> {
        self.memory.take_notices()
    }

    async fn open(&mut self, url: Url) -> Result<(), ApiError> {
        if !self.alive() {
            return Err(ApiError::disconnected());
        }
        let bytes = serde_json::to_vec(&json!({"v":1,"op":"open","url":url.as_str()}))
            .map_err(|error| ApiError::internal(error.to_string()))?;
        timeout(
            Duration::from_secs(5),
            write(&mut *self.control.lock().await, &bytes),
        )
        .await
        .map_err(|_| ApiError::disconnected())?
        .map_err(|_| ApiError::disconnected())
    }

    async fn close(&mut self) -> Result<(), ApiError> {
        self.closing.store(true, Ordering::Release);
        finish(&self.main, &self.control)
            .await
            .map_err(|error| ApiError::internal(error.to_string()))?;
        self.stop.cancel();
        while !self.tasks.is_empty() {
            match timeout(Duration::from_secs(6), &mut self.tasks[0]).await {
                Ok(outcome) => {
                    drop(self.tasks.swap_remove(0));
                    outcome
                        .map_err(|error| ApiError::internal(error.to_string()))?
                        .map_err(|error| ApiError::internal(error.to_string()))?;
                }
                Err(_) => {
                    return Err(ApiError::internal(
                        "browser channels have not finished closing",
                    ));
                }
            }
        }
        self.alive.store(false, Ordering::Release);
        Ok(())
    }

    fn alive(&self) -> bool {
        self.alive.load(Ordering::Acquire)
            && !self.stop.is_cancelled()
            && self.network.has_proxy()
            && matches!(self.main.try_wait(), Ok(None))
    }
}

/// Asks the browser to close, then ends whatever is still running.
async fn finish(
    main: &BrowserChild,
    control: &Mutex<WriteHalf<NamedPipeServer>>,
) -> io::Result<()> {
    if matches!(main.try_wait(), Ok(None)) {
        let _ = timeout(
            Duration::from_secs(2),
            write(&mut *control.lock().await, CLOSE_COMMAND),
        )
        .await;
        if wait_for_exit(main, CLOSE_LIMIT).await.is_ok() {
            return Ok(());
        }
    }
    main.terminate();
    wait_for_exit(main, Duration::from_secs(5)).await
}

async fn wait_for_exit(child: &BrowserChild, limit: Duration) -> io::Result<()> {
    timeout(limit, async {
        loop {
            if child.try_wait()?.is_some() {
                return Ok(());
            }
            tokio::time::sleep(Duration::from_millis(50)).await;
        }
    })
    .await
    .map_err(io::Error::other)?
}
