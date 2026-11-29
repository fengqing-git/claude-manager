//! What the simulated runtime cannot say of an account, for the `fake` build: the usage its
//! Claude Code would report and who its Linux is signed in as. Tests in the process set them
//! through `cm_daemon::testing`; a daemon run on its own (`CM_FAKE_CHATS`, remote.md 假環境)
//! reads them from `<control folder>/accounts/<account name>.json`:
//!
//! ```json
//! {"signedInAs": "demo@example.com",
//!  "limits": [{"kind": "five_hour", "percentUsed": 100, "resetsAt": "2026-11-22T12:00:00Z"}]}
//! ```
//!
//! The limits go in as a conversation's `usage` event would, so the overview, the scheduler and
//! the notifications all hear of them; each time a file changes it is read again.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, PoisonError};
use std::time::Duration;

use cm_model::InstanceId;
use cm_proto::InstanceView;
use serde::Deserialize;

use crate::daemon::Daemon;
use crate::team::SessionLimit;

const LOOK: Duration = Duration::from_millis(250);
/// A larger file is not one of these.
const MAX_FILE_BYTES: u64 = 64 * 1024;
pub(crate) const FOLDER: &str = "accounts";

/// Who each account's Linux is signed in as, in place of what the runtime says.
#[derive(Debug, Default)]
pub(crate) struct Overlay {
    signed_in: Mutex<HashMap<InstanceId, Option<String>>>,
}

impl Overlay {
    /// `None` takes the place back from the runtime.
    pub(crate) fn sign_in(&self, account: InstanceId, email: Option<Option<String>>) {
        let mut signed_in = self
            .signed_in
            .lock()
            .unwrap_or_else(PoisonError::into_inner);
        match email {
            Some(email) => {
                signed_in.insert(account, email);
            }
            None => {
                signed_in.remove(&account);
            }
        }
    }

    pub(super) fn applied(&self, view: &InstanceView) -> InstanceView {
        let mut view = view.clone();
        if let Some(email) = self
            .signed_in
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .get(&view.instance.id)
        {
            view.status.signed_in_as.clone_from(email);
        }
        view
    }
}

/// One account's file.
#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct Played {
    #[serde(default)]
    signed_in_as: Option<String>,
    #[serde(default)]
    limits: Vec<PlayedLimit>,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct PlayedLimit {
    kind: String,
    percent_used: f64,
    #[serde(default)]
    resets_at: Option<String>,
}

/// Reports `limits` of `account` as one of its conversations would.
pub(crate) async fn report(
    daemon: &Daemon,
    account: InstanceId,
    limits: &[(String, f64, Option<String>)],
) {
    let limits: Vec<SessionLimit<'_>> = limits
        .iter()
        .map(|(kind, percent_used, resets_at)| SessionLimit {
            kind,
            percent_used: *percent_used,
            resets_at: resets_at.as_deref(),
        })
        .collect();
    daemon.team.observe_session_usage(account, &limits).await;
}

/// Reads `<folder>/accounts/` while the daemon runs.
pub(crate) fn follow(daemon: &Arc<Daemon>, folder: &Path) {
    let folder = folder.join(FOLDER);
    let stopping = daemon.closing.clone();
    let daemon = Arc::downgrade(daemon);
    tokio::spawn(async move {
        let mut seen: HashMap<PathBuf, Vec<u8>> = HashMap::new();
        loop {
            tokio::select! {
                () = stopping.cancelled() => return,
                () = tokio::time::sleep(LOOK) => {}
            }
            let Some(daemon) = daemon.upgrade() else {
                return;
            };
            for (path, bytes) in files(&folder).await {
                if seen.get(&path) == Some(&bytes) {
                    continue;
                }
                apply(&daemon, &path, &bytes).await;
                seen.insert(path, bytes);
            }
        }
    });
}

async fn files(folder: &Path) -> Vec<(PathBuf, Vec<u8>)> {
    let Ok(mut entries) = tokio::fs::read_dir(folder).await else {
        return Vec::new();
    };
    let mut files = Vec::new();
    while let Ok(Some(entry)) = entries.next_entry().await {
        let path = entry.path();
        let is_small = entry
            .metadata()
            .await
            .is_ok_and(|metadata| metadata.is_file() && metadata.len() <= MAX_FILE_BYTES);
        if !is_small || path.extension().and_then(|ext| ext.to_str()) != Some("json") {
            continue;
        }
        if let Ok(bytes) = tokio::fs::read(&path).await {
            files.push((path, bytes));
        }
    }
    files
}

async fn apply(daemon: &Arc<Daemon>, path: &Path, bytes: &[u8]) {
    let Some(name) = path.file_stem().and_then(|stem| stem.to_str()) else {
        return;
    };
    let Ok(played) = serde_json::from_slice::<Played>(bytes) else {
        tracing::warn!(file = %path.display(), "a played account's file is not of the expected shape");
        return;
    };
    let name = name.to_owned();
    let found = daemon
        .store
        .call(move |store| {
            Ok(store
                .list_instances()?
                .into_iter()
                .find(|instance| instance.name.as_str().eq_ignore_ascii_case(&name))
                .map(|instance| instance.id))
        })
        .await;
    let Ok(Some(account)) = found else {
        tracing::warn!(file = %path.display(), "no account goes by a played file's name");
        return;
    };
    daemon
        .remote_accounts
        .fake
        .sign_in(account, Some(played.signed_in_as));
    let limits: Vec<(String, f64, Option<String>)> = played
        .limits
        .into_iter()
        .map(|limit| (limit.kind, limit.percent_used, limit.resets_at))
        .collect();
    report(daemon, account, &limits).await;
    daemon.remote_accounts.stir();
}
