//! Signing in to the in-process stand-in for the account server, with intervals short
//! enough for tests.

use std::sync::Arc;
use std::time::Duration;

use cm_client::Client;
use cm_daemon::auth::ServerConfig;
use cm_daemon::auth::fake::{FakeAccountServer, TURNSTILE_TOKEN};
use cm_daemon::{
    Endpoints, Intervals, Membership, MonitoringIntervals, Options, RuntimeChoice, Timing,
};
use cm_platform::SecretStore;
use cm_proto::method;
use cm_proto::{AuthPurpose, AuthStatus, SendAuthCode, SignIn};
use tempfile::TempDir;

use super::{TestDaemon, test_shortcuts};

pub const EMAIL: &str = "zoe@example.com";

/// Refreshes every few seconds and rechecks the sign-in often.
pub fn quick() -> Intervals {
    Intervals {
        refresh: Duration::from_secs(3),
        // Only the tests of reading it alone read the profile between syncs.
        profile: Duration::from_secs(3600),
        retry: Duration::from_millis(200),
        tick: Duration::from_millis(50),
        request_limit: Duration::from_secs(30),
        renewal_limit: Duration::from_secs(90),
        updates: Duration::from_secs(3600),
        deliveries: Duration::from_millis(300),
        monitoring: MonitoringIntervals {
            send: Duration::from_millis(50),
            heartbeat: Duration::from_millis(300),
            refresh_floor: Duration::ZERO,
            verify: Duration::from_millis(200),
            hook_grace: Duration::from_secs(2),
        },
        web_sign_in: Duration::from_secs(60),
    }
}

pub fn endpoints(server: &FakeAccountServer, intervals: Intervals) -> Endpoints {
    endpoints_for(server.config(), intervals)
}

fn endpoints_for(config: ServerConfig, intervals: Intervals) -> Endpoints {
    Endpoints {
        membership: Membership::Server(config.with_intervals(intervals)),
        ..Endpoints::unchecked()
    }
}

/// A daemon (simulated accounts) that checks membership with `server`.
pub async fn daemon(server: &FakeAccountServer, timing: Timing) -> TestDaemon {
    daemon_in(TempDir::new().unwrap(), server, timing).await
}

pub async fn daemon_in(dir: TempDir, server: &FakeAccountServer, timing: Timing) -> TestDaemon {
    let secrets = Arc::new(cm_platform::MemoryStore::new());
    daemon_with_secrets(dir, secrets, server, timing).await
}

/// A daemon that keeps its secrets in `secrets`, as a restarted daemon finds the keychain.
pub async fn daemon_with_secrets(
    dir: TempDir,
    secrets: Arc<cm_platform::MemoryStore>,
    server: &FakeAccountServer,
    timing: Timing,
) -> TestDaemon {
    daemon_with_wrapped_secrets(dir, secrets, |secrets| secrets, server, quick(), timing).await
}

/// The same, reaching `secrets` through what `wrap` makes of them (one that fails, say),
/// and talking to `server` as often as `intervals` say.
pub async fn daemon_with_wrapped_secrets(
    dir: TempDir,
    secrets: Arc<cm_platform::MemoryStore>,
    wrap: impl FnOnce(Arc<dyn SecretStore>) -> Arc<dyn SecretStore>,
    server: &FakeAccountServer,
    intervals: Intervals,
    timing: Timing,
) -> TestDaemon {
    daemon_for(dir, secrets, wrap, server.config(), intervals, timing).await
}

/// A daemon that keeps its sign-in in `secrets` and knows the server as `config` says (another
/// address of it, say). Its accounts keep this computer's browser: the phone's "sign in at the
/// computer" follows the sign-ins waiting there, while Chrome in Linux takes them over at once.
pub async fn daemon_with_config(
    dir: TempDir,
    secrets: Arc<cm_platform::MemoryStore>,
    config: ServerConfig,
    timing: Timing,
) -> TestDaemon {
    let choice = cm_daemon::GuestBrowserChoice::Never;
    daemon_choosing(dir, secrets, |s| s, config, quick(), timing, choice).await
}

async fn daemon_for(
    dir: TempDir,
    secrets: Arc<cm_platform::MemoryStore>,
    wrap: impl FnOnce(Arc<dyn SecretStore>) -> Arc<dyn SecretStore>,
    config: ServerConfig,
    intervals: Intervals,
    timing: Timing,
) -> TestDaemon {
    let choice = cm_daemon::GuestBrowserChoice::Always;
    daemon_choosing(dir, secrets, wrap, config, intervals, timing, choice).await
}

/// A daemon whose accounts' browser follows the signed-in person's team browser switch, as the
/// shipped one, reading the profile alone every `profile`.
pub async fn following_team_browser(
    dir: TempDir,
    secrets: Arc<cm_platform::MemoryStore>,
    server: &FakeAccountServer,
    profile: Duration,
) -> TestDaemon {
    let intervals = Intervals { profile, ..quick() };
    let choice = cm_daemon::GuestBrowserChoice::Server;
    let timing = super::fast_timing();
    daemon_choosing(
        dir,
        secrets,
        |s| s,
        server.config(),
        intervals,
        timing,
        choice,
    )
    .await
}

async fn daemon_choosing(
    dir: TempDir,
    secrets: Arc<cm_platform::MemoryStore>,
    wrap: impl FnOnce(Arc<dyn SecretStore>) -> Arc<dyn SecretStore>,
    config: ServerConfig,
    intervals: Intervals,
    timing: Timing,
    guest_browser: cm_daemon::GuestBrowserChoice,
) -> TestDaemon {
    let shortcuts = test_shortcuts(dir.path(), "/bin/zsh");
    let home = shortcuts.home.clone();
    let endpoints = endpoints_for(config, intervals);
    TestDaemon::launch_with_secrets(dir, secrets, |paths, secrets, open_app| Options {
        paths: paths.clone(),
        runtime: RuntimeChoice::Fake,
        secrets: wrap(secrets),
        home,
        timing,
        shortcuts,
        endpoints,
        open_app,
        guest_browser,
    })
    .await
}

/// Asks for a code and signs in with it, as the app does.
pub async fn sign_in(client: &Client, server: &FakeAccountServer, email: &str) -> AuthStatus {
    client
        .call::<method::AuthSendCode>(SendAuthCode {
            email: email.into(),
            purpose: AuthPurpose::Login,
            turnstile_token: TURNSTILE_TOKEN.into(),
        })
        .await
        .unwrap();
    let code = server.code_for(email).expect("the fake sent a code");
    client
        .call::<method::AuthLogin>(SignIn {
            email: email.into(),
            code,
        })
        .await
        .unwrap()
}
