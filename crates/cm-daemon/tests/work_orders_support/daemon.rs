//! The daemon under test, in a runtime of its own so that a test can also end it the way a
//! crash would: every task it runs dropped at once, nothing paused or stored on the way out.

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;

use cm_client::{Client, ConnectOptions};
use cm_daemon::{Endpoints, LogFeed, Options, RuntimeChoice, serve};
use cm_model::Profile;
use cm_platform::{MemoryStore, Paths};
use cm_proto::ClientKind;
use tokio::sync::oneshot;
use tokio_util::sync::CancellationToken;

use crate::common::{AppRequests, fast_timing, take_lock, test_shortcuts};

pub struct Daemon {
    pub root: PathBuf,
    pub paths: Paths,
    secrets: Arc<MemoryStore>,
    shutdown: CancellationToken,
    crash: Option<oneshot::Sender<()>>,
    thread: Option<std::thread::JoinHandle<()>>,
}

impl Daemon {
    /// Starts a daemon on `root`'s data folder, keeping secrets in `secrets` across restarts;
    /// a minute of a worker's rest lasts `rest_unit`.
    pub async fn start(root: &Path, secrets: Arc<MemoryStore>, rest_unit: Duration) -> Self {
        let paths = Paths::with_root(Profile::Dev, root.join("data"));
        let lock = take_lock(&paths).await;
        let shortcuts = test_shortcuts(root, "/bin/zsh");
        let options = Options {
            paths: paths.clone(),
            runtime: RuntimeChoice::Fake,
            secrets: Arc::clone(&secrets) as Arc<dyn cm_platform::SecretStore>,
            home: std::env::home_dir().unwrap(),
            timing: cm_daemon::Timing {
                team_rest_unit: rest_unit,
                ..fast_timing()
            },
            shortcuts,
            endpoints: Endpoints::unchecked(),
            open_app: AppRequests::default().opener(),
        };
        let shutdown = CancellationToken::new();
        let (crash, crashed) = oneshot::channel::<()>();
        let stop = shutdown.clone();
        let thread = std::thread::Builder::new()
            .name("daemon".into())
            .spawn(move || {
                let runtime = tokio::runtime::Builder::new_multi_thread()
                    .worker_threads(4)
                    .enable_all()
                    .build()
                    .unwrap();
                let is_crash = runtime.block_on(async move {
                    tokio::select! {
                        served = serve(options, lock, LogFeed::new(), stop) => {
                            served.unwrap();
                            false
                        }
                        _ = crashed => true,
                    }
                });
                if is_crash {
                    runtime.shutdown_background();
                } else {
                    runtime.shutdown_timeout(Duration::from_secs(5));
                }
            })
            .unwrap();
        let daemon = Self {
            root: root.to_owned(),
            paths,
            secrets,
            shutdown,
            crash: Some(crash),
            thread: Some(thread),
        };
        let deadline = tokio::time::Instant::now() + Duration::from_secs(20);
        while tokio::net::UnixStream::connect(daemon.paths.socket())
            .await
            .is_err()
        {
            assert!(tokio::time::Instant::now() < deadline, "the daemon started");
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
        daemon
    }

    pub fn options(&self) -> ConnectOptions {
        ConnectOptions::existing(ClientKind::Cli, self.paths.socket())
    }

    pub async fn client(&self) -> Client {
        Client::connect(&self.options()).await.unwrap()
    }

    pub fn secrets(&self) -> Arc<MemoryStore> {
        Arc::clone(&self.secrets)
    }

    /// Stops it the way a signal would: running tasks pause and are stored.
    pub async fn stop(mut self) {
        self.shutdown.cancel();
        self.join().await;
    }

    /// Ends it at once, as a crash would: nothing it runs gets to clean up.
    pub async fn crash(mut self) {
        if let Some(crash) = self.crash.take() {
            let _ = crash.send(());
        }
        self.join().await;
    }

    async fn join(&mut self) {
        if let Some(thread) = self.thread.take() {
            tokio::time::timeout(
                Duration::from_secs(40),
                tokio::task::spawn_blocking(move || thread.join()),
            )
            .await
            .expect("the daemon ends in time")
            .unwrap()
            .unwrap();
        }
    }
}

impl Drop for Daemon {
    fn drop(&mut self) {
        self.shutdown.cancel();
    }
}
