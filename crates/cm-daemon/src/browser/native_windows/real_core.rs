//! Lets `account_archive/browser_real_core_tests.rs` drive a real core; its header explains when
//! and how those tests run.

use std::io::{self, Write};
use std::path::Path;
use std::sync::{Arc, Mutex as StdMutex, PoisonError};

use cm_model::Instance;
use cm_netstack::{NetConfig, NetStack, ProxyConfig};
use cm_platform::BrowserEncryptionKey;
use cm_store::BrowserIdentity;

use super::bundle::Bundle;
use super::real_core_site::{Report, Site};
use super::session;
use crate::browser::runtime::{Launch, Session};

/// While set, conversions use this core instead of the installed one and its service.
static REKEY_CORE: StdMutex<Option<Arc<Bundle>>> = StdMutex::new(None);
static DIAGNOSTICS: StdMutex<Vec<u8>> = StdMutex::new(Vec::new());

pub(super) fn rekey_core() -> Option<Arc<Bundle>> {
    REKEY_CORE
        .lock()
        .unwrap_or_else(PoisonError::into_inner)
        .clone()
}

pub(super) fn convert_with(bundle: Bundle) {
    *REKEY_CORE.lock().unwrap_or_else(PoisonError::into_inner) = Some(Arc::new(bundle));
}

struct DiagnosticLog;

impl Write for DiagnosticLog {
    fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
        DIAGNOSTICS
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .extend_from_slice(bytes);
        Ok(bytes.len())
    }

    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

/// What this process logged as native profile diagnostics, which are only fixed codes.
pub(crate) fn logged_diagnostics() -> String {
    String::from_utf8_lossy(&DIAGNOSTICS.lock().unwrap_or_else(PoisonError::into_inner))
        .into_owned()
}

pub(crate) struct Account<'a> {
    pub instance: &'a Instance,
    pub profile: &'a Path,
    pub identity: BrowserIdentity,
    pub key: Option<BrowserEncryptionKey>,
}

pub(crate) struct RealCore {
    bundle: Arc<Bundle>,
}

impl RealCore {
    /// The core named by the environment, after checking every file against its manifest.
    pub(crate) fn from_environment() -> Self {
        let core = std::env::var_os("BROWSER_ACCOUNT_COPY_CORE")
            .expect("BROWSER_ACCOUNT_COPY_CORE names the core folder");
        let manifest = std::env::var("BROWSER_ACCOUNT_COPY_CORE_SHA256")
            .expect("BROWSER_ACCOUNT_COPY_CORE_SHA256 names the exact core manifest");
        // As the daemon does first thing; elevated, new files are otherwise the Administrators'.
        if std::env::var_os("BROWSER_ACCOUNT_COPY_OWN_NEW_FILES").is_some() {
            cm_platform::own_new_files().expect("new files owned by the token user");
        }
        let bundle = Bundle::load(Path::new(&core), Some(&manifest)).expect("a valid core");
        assert!(
            bundle.profile_crypto && bundle.profile_rekey,
            "the core must declare profile_crypto and profile_rekey"
        );
        let bundle = Arc::new(bundle);
        *REKEY_CORE.lock().unwrap_or_else(PoisonError::into_inner) = Some(Arc::clone(&bundle));
        let _ = tracing_subscriber::fmt()
            .without_time()
            .with_ansi(false)
            .with_env_filter("cm_browser_profile_diagnostic=warn")
            .with_writer(|| DiagnosticLog)
            .try_init();
        Self { bundle }
    }

    async fn open(
        &self,
        account: Account<'_>,
        site: &Site,
        url: &str,
    ) -> Result<Box<dyn Session>, crate::browser::runtime::LaunchFailure> {
        let launch = Launch {
            local: None,
            instance: account.instance.clone(),
            profile: account.profile.to_owned(),
            identity: account.identity,
            encryption_key: account.key,
            url: url.parse().unwrap(),
            network: Arc::new(NetStack::new(NetConfig::new(ProxyConfig {
                host: "127.0.0.1".into(),
                port: site.port(),
                auth: None,
            }))),
            location: None,
            ui_language: None,
        };
        session::launch_bundle(launch, Arc::clone(&self.bundle)).await
    }

    /// Opens the page in a real browser window, waits for its report, and closes normally.
    pub(crate) async fn visit(&self, account: Account<'_>, site: &Site, url: &str) -> Report {
        let profile = account.profile.to_owned();
        let mut browser = match self.open(account, site, url).await {
            Ok(browser) => browser,
            Err(failure) => panic!("{failure:?}\n{}", logged_diagnostics()),
        };
        let report = site.next_report().await;
        let closed = browser.close().await;
        let report = report.expect("the page must report what it read");
        closed.expect("the browser must close normally");
        assert!(!browser.alive());
        let preferences: serde_json::Value = serde_json::from_slice(
            &std::fs::read(profile.join("Default").join("Preferences"))
                .expect("the profile's settings"),
        )
        .unwrap();
        assert_eq!(preferences["profile"]["exit_type"], "Normal");
        report
    }

    /// The core must refuse this account before it opens anything.
    pub(crate) async fn refuses(&self, account: Account<'_>, site: &Site, url: &str) {
        match self.open(account, site, url).await {
            Ok(mut browser) => {
                let _ = browser.close().await;
                panic!("the core accepted an account it must refuse");
            }
            Err(failure) => {
                assert!(
                    failure.retained.is_none(),
                    "a refused core must have exited"
                );
            }
        }
    }
}
