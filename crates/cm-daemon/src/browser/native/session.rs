use std::ffi::OsString;
use std::fs;
use std::io;
use std::os::fd::{AsFd, OwnedFd};
use std::os::unix::fs::OpenOptionsExt;
use std::os::unix::net::UnixStream;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

use cm_netstack::NetStack;
use cm_platform::browser_process::{BrowserChild, BrowserSpawn, spawn_browser_child};
use cm_proto::{ApiError, BrowserUnavailableReason};
use serde_json::json;
use tokio::net::unix::OwnedWriteHalf;
use tokio::sync::Mutex;
use tokio::task::JoinHandle;
use tokio::time::timeout;
use tokio_util::sync::CancellationToken;
use url::Url;

use super::{bundle::Bundle, memory, process, profile, profile_diagnostics, shutdown};
use crate::browser::control::read;
pub(super) use crate::browser::control::write;
use crate::browser::exit_report::{self, Ended, Status, StopWhy};
use crate::browser::local_services::{PolicyControl, read_control_frames};
use crate::browser::runtime::{Launch, LaunchFailure, Session};
use crate::browser::{broker, core_check, memory_watch};

/// The browser writes its profile and cookies while closing; ended sooner, it leaves them half
/// written, and the next start refuses the profile until they are rolled back.
pub(super) const CLOSE_LIMIT: Duration = Duration::from_secs(15);
pub(super) const KILL_LIMIT: Duration = Duration::from_secs(5);

pub(in crate::browser) async fn availability() -> Result<(), BrowserUnavailableReason> {
    load().await.map(|_| ())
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

pub(in crate::browser) async fn launch(launch: Launch) -> Result<Box<dyn Session>, LaunchFailure> {
    let bundle = load().await?;
    launch_bundle(launch, bundle, Vec::new()).await
}

pub(super) async fn launch_bundle(
    launch: Launch,
    bundle: Arc<Bundle>,
    extra: Vec<(OwnedFd, i32)>,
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
    let supports_devtools = bundle.devtools;
    let supports_profile_crypto = bundle.profile_crypto;
    let supports_profile_rekey = bundle.profile_rekey;
    let encryption_version = launch.identity.encryption_version;
    if encryption_version != 0 && !supports_profile_crypto {
        return Err(BrowserUnavailableReason::CoreInvalid.into());
    }
    let regional = launch.regional()?;
    let profile = launch.profile.clone();
    let ready = tokio::task::spawn_blocking(move || start(bundle, &profile, extra))
        .await
        .map_err(|_| BrowserUnavailableReason::IsolationUnavailable)?
        .map_err(|error| {
            tracing::warn!(%error, "native browser spawn failed");
            BrowserUnavailableReason::IsolationUnavailable
        })?;
    let (control, network, processes, main, bundle, profile, singleton) = ready;
    #[cfg(test)]
    let network_test_socket = network
        .try_clone()
        .map_err(|_| BrowserUnavailableReason::IsolationUnavailable)?;
    let control = tokio::net::UnixStream::from_std(control)
        .map_err(|_| BrowserUnavailableReason::IsolationUnavailable)?;
    let (mut reader, writer) = control.into_split();
    let network = tokio::net::UnixStream::from_std(network)
        .map_err(|_| BrowserUnavailableReason::IsolationUnavailable)?;
    let (network_reader, network_writer) = network.into_split();
    let alive = Arc::new(AtomicBool::new(true));
    // Set before the daemon closes the browser, so its exit is not reported as unexpected.
    let closing = Arc::new(AtomicBool::new(false));
    let children = Arc::new(process::Children::default());
    let (memory_reporter, memory) = memory_watch::reports();
    let memory_closed = memory.closed_flag();
    let why = StopWhy::default();
    let mut session = NativeSession {
        control: Arc::new(Mutex::new(writer)),
        main: Arc::clone(&main),
        stop: stop.clone(),
        alive: alive.clone(),
        closing: closing.clone(),
        network: Arc::clone(&launch.network),
        tasks: Vec::new(),
        devtools: None,
        children: children.clone(),
        memory,
        singleton: Some(singleton),
        #[cfg(test)]
        network_test_socket,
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
    let process_stop = stop.clone();
    let process_why = why.clone();
    session.tasks.push(tokio::spawn(async move {
        let outcome = process::serve(
            processes,
            bundle,
            profile,
            main,
            (process_stop.clone(), process_why),
            children,
            regional,
        )
        .await;
        process_stop.cancel();
        outcome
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
        let mut expected = json!({"v":1,"event":"ready","spawn_broker":1});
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
        outcome = timeout(Duration::from_secs(90), ready) => outcome,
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
    let watched = memory::Watched {
        main: Arc::clone(&session.main),
        children: Arc::clone(&session.children),
    };
    session.tasks.push(tokio::spawn(memory_watch::watch(
        account,
        memory_watch::limit(),
        watched,
        stop.clone(),
        memory_reporter,
    )));
    let monitor_devtools = session.devtools.clone();
    let monitor_stop = stop.clone();
    let monitor_closing = Arc::clone(&closing);
    let monitor_main = Arc::clone(&session.main);
    let monitor_network = Arc::clone(&session.network);
    let monitor_control = Arc::clone(&session.control);
    let monitor_children = Arc::clone(&session.children);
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
                .map(|exit| match exit.signal {
                    Some(signal) => Status::Signal(signal),
                    None => Status::Code(exit.code.unwrap_or(-1)),
                })
        })
        .await;
        exit_report::log(account, cause, status, &why);
        if let Some(hub) = &monitor_devtools {
            hub.close();
        }
        alive.store(false, Ordering::Release);
        monitor_stop.cancel();
        shutdown::finish(&monitor_main, &monitor_control, &monitor_children).await
    }));
    Ok(Box::new(session))
}

pub(super) type Started = (
    UnixStream,
    UnixStream,
    UnixStream,
    Arc<BrowserChild>,
    Arc<Bundle>,
    PathBuf,
    tempfile::TempDir,
);

pub(super) fn start(
    bundle: Arc<Bundle>,
    profile: &Path,
    extra: Vec<(OwnedFd, i32)>,
) -> io::Result<Started> {
    if !extra.is_empty()
        && (!bundle.diagnostic || extra.len() != 2 || extra[0].1 != 3 || extra[1].1 != 4)
    {
        return Err(io::Error::other(
            "private diagnostics require a diagnostic core",
        ));
    }
    let profile = profile::prepare(profile)?;
    crate::browser::journals::recover(&profile);
    let singleton = profile::singleton()?;
    let (control, control_child) = UnixStream::pair()?;
    let (network, network_child) = UnixStream::pair()?;
    let (processes, process_child) = UnixStream::pair()?;
    let mut arguments = vec![
        bundle.main.as_os_str().to_os_string(),
        format!("--user-data-dir={}", profile.display()).into(),
        "--cm-browser-control-handle=5".into(),
        "--cm-browser-network-handle=6".into(),
        "--cm-browser-spawn-handle=7".into(),
    ];
    if !extra.is_empty() {
        arguments.push("--remote-debugging-pipe".into());
    }
    let user_home = cm_platform::user_home_dir()?;
    let environment = [
        (OsString::from("HOME"), user_home.into_os_string()),
        (
            "TMPDIR".into(),
            profile.join("tmp").as_os_str().to_os_string(),
        ),
        ("PATH".into(), "/usr/bin:/bin".into()),
        ("LANG".into(), "en_US.UTF-8".into()),
        ("CM_CHROMIUM_MANAGED_BROWSER".into(), "1".into()),
        (
            "CM_CHROMIUM_SINGLETON_DIR".into(),
            singleton.path().as_os_str().to_os_string(),
        ),
    ];
    #[cfg(test)]
    let environment = {
        let mut values = environment.to_vec();
        if bundle.diagnostic
            && cm_platform::env_override(cm_platform::EnvOverride::NativeUiFirstFrameDiagnostics)
                .as_deref()
                == Some(std::ffi::OsStr::new("1"))
        {
            values.push(("CM_NATIVE_UI_FIRST_FRAME_DIAGNOSTICS".into(), "1".into()));
        }
        values
    };
    let mut descriptors = vec![
        (control_child.as_fd(), 5),
        (network_child.as_fd(), 6),
        (process_child.as_fd(), 7),
    ];
    descriptors.extend(extra.iter().map(|(fd, target)| (fd.as_fd(), *target)));
    let diagnostic_log = if bundle.diagnostic || cfg!(test) {
        Some(
            fs::OpenOptions::new()
                .append(true)
                .create(true)
                .mode(0o600)
                .custom_flags(libc::O_NOFOLLOW)
                .open(profile.join("cm-diagnostic-stderr.log"))?,
        )
    } else {
        None
    };
    if let Some(log) = &diagnostic_log {
        descriptors.push((log.as_fd(), 2));
    }
    bundle.unchanged()?;
    let main = Arc::new(spawn_browser_child(&BrowserSpawn {
        program: &bundle.launcher,
        arguments: &arguments,
        environment: &environment,
        directory: Some(&profile),
        descriptors: &descriptors,
        process_group: Some(0),
        disclaim_responsibility: true,
        cpu_mitigations: true,
    })?);
    control.set_nonblocking(true)?;
    network.set_nonblocking(true)?;
    Ok((
        control, network, processes, main, bundle, profile, singleton,
    ))
}

struct NativeSession {
    closing: Arc<AtomicBool>,
    control: Arc<Mutex<OwnedWriteHalf>>,
    main: Arc<BrowserChild>,
    stop: CancellationToken,
    alive: Arc<AtomicBool>,
    network: Arc<NetStack>,
    tasks: Vec<JoinHandle<io::Result<()>>>,
    devtools: Option<Arc<crate::browser::devtools::Hub>>,
    children: Arc<process::Children>,
    memory: memory_watch::Reports,
    singleton: Option<tempfile::TempDir>,
    #[cfg(test)]
    network_test_socket: UnixStream,
}

impl Drop for NativeSession {
    fn drop(&mut self) {
        self.closing.store(true, Ordering::Release);
        self.stop.cancel();
        let _ = self.main.signal(true);
    }
}

#[async_trait::async_trait]
impl Session for NativeSession {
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
        if matches!(self.main.try_wait(), Ok(None)) {
            let _ = timeout(
                Duration::from_secs(2),
                write(&mut *self.control.lock().await, br#"{"v":1,"op":"close"}"#),
            )
            .await;
            let _ = wait_for_exit(&self.main, CLOSE_LIMIT).await;
        }
        self.stop.cancel();
        self.main
            .signal(true)
            .map_err(|error| ApiError::internal(error.to_string()))?;
        wait_for_exit(&self.main, KILL_LIMIT)
            .await
            .map_err(|error| ApiError::internal(error.to_string()))?;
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
                        "browser helpers have not finished closing",
                    ));
                }
            }
        }
        self.children
            .shutdown()
            .await
            .map_err(|error| ApiError::internal(error.to_string()))?;
        self.alive.store(false, Ordering::Release);
        self.singleton.take();
        Ok(())
    }

    fn alive(&self) -> bool {
        self.alive.load(Ordering::Acquire)
            && !self.stop.is_cancelled()
            && self.network.has_proxy()
            && matches!(self.main.try_wait(), Ok(None))
    }

    #[cfg(test)]
    fn break_network_ipc_for_test(&self) -> io::Result<()> {
        self.network_test_socket.shutdown(std::net::Shutdown::Both)
    }
}

pub(super) async fn wait_for_exit(child: &BrowserChild, limit: Duration) -> io::Result<()> {
    timeout(limit, async {
        loop {
            if child.try_wait()?.is_some() {
                return Ok(());
            }
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
    })
    .await
    .map_err(io::Error::other)?
}
