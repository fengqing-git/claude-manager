//! Install reports (`docs/app-store.md`〈安裝回報〉): the store hears what this computer installed,
//! updated and removed, which counts installs and lets people rate. Reports never decide whether a
//! plugin runs, so they never fail whoever installs: one the server can't take now (offline, too
//! many, its own failure, the plugin under maintenance, the store closed, nobody signed in) is kept
//! here and sent again; one it never will take (no such plugin or version, gone for good) is
//! dropped.

use std::path::Path;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::Duration;

use serde::{Deserialize, Serialize};
use serde_json::json;
use tokio::sync::Notify;
use tokio::time::Instant;
use tokio_util::sync::CancellationToken;

use super::text::is_slug;
use super::{AppStore, saved};
use crate::auth::Refusal;
use crate::auth::client::Call;
use crate::update::version::Version;

const FILE: &str = "reports.json";
const FILE_LIMIT: u64 = 256 * 1024;
/// The most reports kept; with one per plugin, far more than anyone installs.
const MAX_REPORTS: usize = 500;
/// How long kept reports wait before they are sent again.
const RETRY: Duration = Duration::from_secs(10 * 60);

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", tag = "kind")]
pub(super) enum Report {
    Installed { slug: String, version: String },
    Removed { slug: String },
}

impl Report {
    fn slug(&self) -> &str {
        match self {
            Self::Installed { slug, .. } | Self::Removed { slug } => slug,
        }
    }
}

pub(super) struct ReportsState {
    pending: Mutex<Vec<Report>>,
    wake: Notify,
}

impl ReportsState {
    pub(super) fn load(folder: &Path) -> Self {
        let pending: Vec<Report> = saved::read(&folder.join(FILE), FILE_LIMIT).unwrap_or_default();
        Self {
            pending: Mutex::new(pending),
            wake: Notify::new(),
        }
    }

    /// Sends what is kept soon.
    pub(super) fn wake(&self) {
        self.wake.notify_one();
    }

    fn pending(&self) -> MutexGuard<'_, Vec<Report>> {
        self.pending.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Keeps `report` in place of any earlier one of the same plugin: the store only needs the
    /// latest.
    fn queue(&self, report: Report) {
        let mut pending = self.pending();
        pending.retain(|kept| kept.slug() != report.slug());
        pending.push(report);
        let extra = pending.len().saturating_sub(MAX_REPORTS);
        pending.drain(..extra);
    }
}

/// What became of one report.
#[derive(Debug, PartialEq, Eq)]
enum Sent {
    Done,
    Later,
    Dropped,
}

impl AppStore {
    /// Tells the store that this computer installed or updated `slug` to `version`. Kept and
    /// sent again later when the server can't take it now; never fails the caller.
    #[allow(dead_code, reason = "installing and updating calls it")]
    pub(crate) fn report_installed(&self, slug: &str, version: &str) {
        if !is_slug(slug) || Version::parse(version).is_none() {
            tracing::warn!(slug, version, "an install report of no plugin of the store");
            return;
        }
        self.reports.queue(Report::Installed {
            slug: slug.to_owned(),
            version: version.to_owned(),
        });
        self.reports.wake();
    }

    /// Tells the store that this computer removed `slug`, as [`Self::report_installed`] does.
    #[allow(dead_code, reason = "installing and updating calls it")]
    pub(crate) fn report_removed(&self, slug: &str) {
        if !is_slug(slug) {
            tracing::warn!(slug, "a removal report of no plugin of the store");
            return;
        }
        self.reports.queue(Report::Removed {
            slug: slug.to_owned(),
        });
        self.reports.wake();
    }

    /// Sends the kept reports and keeps those to send again; `true` while any are left.
    pub(super) async fn send_reports(&self) -> bool {
        let pending = self.reports.pending().clone();
        if pending.is_empty() {
            return false;
        }
        if self.check_open().is_ok() {
            for report in &pending {
                if self.send_report(report).await != Sent::Later {
                    self.reports.pending().retain(|kept| kept != report);
                }
            }
        }
        let left = self.reports.pending().clone();
        saved::write(self.data_dir.join(FILE), &left).await;
        !left.is_empty()
    }

    async fn send_report(&self, report: &Report) -> Sent {
        let call = match report {
            Report::Installed { slug, version } => Call::post(
                "/v1/store/installs",
                &json!({"slug": slug, "version": version}),
            ),
            Report::Removed { slug } => Call::delete(format!("/v1/store/installs?slug={slug}")),
        };
        match self.auth.authed_detailed(call).await {
            Ok(_) => Sent::Done,
            Err(refusal) => {
                if refusal.is("store_closed") {
                    self.closed_by_server().await;
                }
                let sent = after(&refusal);
                tracing::info!(
                    slug = report.slug(),
                    code = %refusal.error.code,
                    server = refusal.code.as_deref().unwrap_or("none"),
                    again = sent == Sent::Later,
                    "the store didn't take an install report"
                );
                sent
            }
        }
    }
}

/// What the server can't take now goes again; what it never will is dropped.
fn after(refusal: &Refusal) -> Sent {
    match refusal.code.as_deref() {
        Some(
            "not_found" | "version_not_found" | "plugin_unavailable" | "invalid_request"
            | "forbidden",
        ) => Sent::Dropped,
        _ => Sent::Later,
    }
}

/// Sends the kept reports at start, whenever one is added or the store may take them again,
/// and every ten minutes while any are left, until the daemon stops.
pub(super) async fn follow(store: Arc<AppStore>, shutdown: CancellationToken) {
    let mut retry: Option<Instant> = None;
    store.reports.wake();
    loop {
        let wait = async move {
            match retry {
                Some(at) => tokio::time::sleep_until(at).await,
                None => std::future::pending().await,
            }
        };
        tokio::select! {
            () = shutdown.cancelled() => return,
            () = store.reports.wake.notified() => {}
            () = wait => {}
        }
        let left = tokio::select! {
            () = shutdown.cancelled() => return,
            left = store.send_reports() => left,
        };
        retry = left.then(|| Instant::now() + RETRY);
    }
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeMap;

    use cm_proto::ApiError;

    use super::*;

    #[test]
    fn the_store_hears_only_the_latest_report_of_each_plugin() {
        let state = ReportsState::load(tempfile::tempdir().unwrap().path());
        state.queue(Report::Installed {
            slug: "weather-helper".into(),
            version: "1.0.0".into(),
        });
        state.queue(Report::Installed {
            slug: "quick-notes".into(),
            version: "2.0.0".into(),
        });
        state.queue(Report::Removed {
            slug: "weather-helper".into(),
        });
        assert_eq!(
            *state.pending(),
            [
                Report::Installed {
                    slug: "quick-notes".into(),
                    version: "2.0.0".into()
                },
                Report::Removed {
                    slug: "weather-helper".into()
                },
            ]
        );
        let json = serde_json::to_value(&*state.pending()).unwrap();
        assert_eq!(
            json[1],
            json!({"kind": "removed", "slug": "weather-helper"})
        );
    }

    #[test]
    fn only_what_the_server_never_takes_is_dropped() {
        let refusal = |code: Option<&str>| Refusal {
            error: ApiError::internal("refused"),
            code: code.map(str::to_owned),
            params: BTreeMap::new(),
        };
        for code in ["not_found", "version_not_found", "plugin_unavailable"] {
            assert_eq!(after(&refusal(Some(code))), Sent::Dropped, "{code}");
        }
        for code in [
            Some("rate_limited"),
            Some("plugin_maintenance"),
            Some("internal"),
            Some("store_closed"),
            None,
        ] {
            assert_eq!(after(&refusal(code)), Sent::Later, "{code:?}");
        }
    }
}
