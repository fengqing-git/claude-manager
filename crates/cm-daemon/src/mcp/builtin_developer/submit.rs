//! Sending a plugin from its folder (`plugin_submit`, `plugin_update`): Claude Manager packs it the
//! way `cm-plugin source` does, with the same refusals (the home folder, system folders, links,
//! files that look like secrets, more than the developer's quota), then declares, uploads and
//! finishes the submission as the store's API has it. Nothing reaches the store until the folder
//! has passed every check.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::time::Duration;

use cm_plugin_cli::report::Severity;
use cm_plugin_cli::{Lang, Outcome, Report};
use serde_json::{Value, json};

use super::remote::{self, Caller, ME, SUBMISSIONS, refused, refused_with};
use crate::developer::account::is_id;
use crate::developer::api::{Request, with_query};
use crate::plugins::dev::sdk::{self, Sdk};
use crate::plugins::dev::tools::{Failure, Origin};

/// What the store takes in one chunk when it does not say.
const DEFAULT_CHUNK_BYTES: u64 = 4 * 1024 * 1024;
/// How long to wait before sending a chunk again while the store takes another.
const BUSY_PAUSE: Duration = Duration::from_secs(2);
/// Requests besides one per chunk before giving up an upload.
const SPARE_REQUESTS: u64 = 8;

/// One plugin to send.
pub(super) struct Sending {
    pub(super) folder: String,
    /// The slug the caller named, which must be the manifest's.
    pub(super) slug: Option<String>,
    pub(super) notes: Option<BTreeMap<String, String>>,
    /// A new version of a plugin in the store, rather than a new plugin.
    pub(super) update: bool,
}

/// A packed plugin, ready to upload.
struct Packed {
    slug: String,
    zip: Vec<u8>,
    sha256: String,
    left_out: Vec<String>,
}

pub(super) async fn send(caller: &Caller<'_>, sending: Sending) -> Result<Value, Failure> {
    let folder = caller.origin.folder(&sending.folder).await?;
    let me = caller.send(Request::Get(ME.to_owned())).await?;
    let max_bytes = me["quotas"]["sourceBytes"]
        .as_u64()
        .map_or(cm_plugin_cli::folder::MAX_SOURCE_ZIP, |quota| {
            quota.min(cm_plugin_cli::folder::MAX_SOURCE_ZIP)
        });
    let packed = pack(&caller.origin, folder, caller.home, max_bytes).await?;
    if let Some(given) = &sending.slug
        && *given != packed.slug
    {
        return Err(refused_with(
            "submission_refused",
            BTreeMap::from([
                ("reason".to_owned(), "slug_mismatch".to_owned()),
                ("path".to_owned(), "/slug".to_owned()),
            ]),
        ));
    }
    let is_published = remote::own_plugin(caller, &packed.slug).await?.is_some();
    match (sending.update, is_published) {
        (false, true) => {
            return Err(refused_with(
                "conflict",
                BTreeMap::from([("reason".to_owned(), "published".to_owned())]),
            ));
        }
        (true, false) => return Err(refused_with("not_found", BTreeMap::new())),
        _ => {}
    }
    let size = packed.zip.len() as u64;
    let mut declaration = json!({ "slug": packed.slug, "size": size, "sha256": packed.sha256 });
    if let Some(notes) = sending.notes.filter(|notes| !notes.is_empty()) {
        declaration["releaseNotes"] = json!(notes);
    }
    let declared = caller
        .send(Request::Post(SUBMISSIONS.to_owned(), declaration))
        .await?;
    let id = declared["id"]
        .as_str()
        .filter(|id| is_id(id))
        .ok_or_else(|| Failure::new("internal", "The store's answer had no submission id."))?
        .to_owned();
    let chunk = declared["maxChunkBytes"]
        .as_u64()
        .filter(|bytes| *bytes > 0)
        .unwrap_or(DEFAULT_CHUNK_BYTES);
    upload(caller, &id, &packed.zip, chunk).await?;
    let submission = caller
        .send(Request::PostEmpty(format!("{SUBMISSIONS}/{id}/finish")))
        .await?;
    Ok(json!({
        "submission": submission,
        "source": { "size": size, "sha256": packed.sha256, "leftOut": packed.left_out },
    }))
}

/// Packs `folder` as `cm-plugin source` does, and reads the zip.
async fn pack(
    origin: &Origin<'_>,
    folder: PathBuf,
    home: Option<&Path>,
    max_bytes: u64,
) -> Result<Packed, Failure> {
    let home = home.map(Path::to_path_buf);
    let shown = origin.show(&folder.to_string_lossy());
    let host = folder.to_string_lossy().into_owned();
    let packing = tokio::task::spawn_blocking(move || {
        let out = tempfile::tempdir().map_err(|error| {
            tracing::warn!(%error, "could not make a folder to pack a plugin in");
            Failure::new(
                "internal",
                "Claude Manager could not make a folder to pack the plugin in.",
            )
        })?;
        let sdk = match sdk::find(&folder) {
            Sdk::Found(sdk) => Some(sdk),
            Sdk::NotByPath | Sdk::Missing(_) => None,
        };
        let options = cm_plugin_cli::Options {
            sdk,
            out: Some(out.path().to_owned()),
            home,
            max_source_bytes: Some(max_bytes),
            ..cm_plugin_cli::Options::default()
        };
        let report = cm_plugin_cli::source(&folder, &options);
        let zip = report
            .artifacts
            .iter()
            .find(|artifact| artifact.kind == "source")
            .map(|artifact| std::fs::read(&artifact.file));
        Ok::<_, Failure>((report, zip))
    });
    let (report, zip) = packing
        .await
        .map_err(|_| Failure::new("internal", "Packing the plugin stopped unexpectedly."))??;
    let show = |text: String| text.replace(&host, &shown);
    match report.outcome() {
        Outcome::Ok => {}
        Outcome::Problems => return Err(problems(&report, &show)),
        Outcome::Error => {
            let message = report
                .failure
                .as_ref()
                .map(|failure| show(failure.finding.message(Lang::En)))
                .unwrap_or_default();
            return Err(Failure::new(
                "pack_failed",
                format!("Claude Manager could not pack the plugin's folder: {message}"),
            ));
        }
    }
    let (Some(plugin), Some(Ok(zip))) = (report.plugin.as_ref(), zip) else {
        return Err(Failure::new(
            "pack_failed",
            "Claude Manager packed the plugin but could not read the zip it made.",
        ));
    };
    let sha256 = report
        .artifacts
        .iter()
        .find(|artifact| artifact.kind == "source")
        .map(|artifact| artifact.sha256.clone())
        .unwrap_or_default();
    Ok(Packed {
        slug: plugin.slug.clone(),
        zip,
        sha256,
        left_out: report.left_out.clone(),
    })
}

/// What packing found, the first problem in `params` as the store gives a refusal's.
fn problems(report: &Report, show: &dyn Fn(String) -> String) -> Failure {
    let found: Vec<_> = report
        .failure
        .iter()
        .map(|failure| &failure.finding)
        .chain(&report.findings)
        .filter(|finding| finding.severity != Severity::Ignored)
        .collect();
    let first = found
        .iter()
        .find(|finding| finding.severity == Severity::Error)
        .or(found.first());
    let listed: Vec<Value> = found
        .iter()
        .map(|finding| {
            json!({
                "code": finding.code,
                "severity": finding.severity,
                "message": show(finding.message(Lang::En)),
                "file": finding.file,
                "path": finding.path,
                "line": finding.line,
            })
        })
        .collect();
    let (code, message, path) = first.map_or(("problems", String::new(), String::new()), |first| {
        (
            first.code,
            show(first.message(Lang::En)),
            first
                .file
                .clone()
                .or_else(|| first.path.clone())
                .unwrap_or_default(),
        )
    });
    Failure::new(
        "source_problems",
        format!(
            "Claude Manager did not send the plugin: packing its folder found problems. The \
             first: {message} Fix every one in problems, then send it again."
        ),
    )
    .param("reason", code)
    .param("path", path)
    .with("problems", Value::Array(listed))
}

/// Uploads `zip` in chunks of at most `chunk` bytes, from where the store says it is.
async fn upload(caller: &Caller<'_>, id: &str, zip: &[u8], chunk: u64) -> Result<(), Failure> {
    let size = zip.len() as u64;
    let path = format!("{SUBMISSIONS}/{id}/content");
    let mut offset = 0;
    let mut left = size.div_ceil(chunk) + SPARE_REQUESTS;
    while offset < size {
        if left == 0 {
            return Err(Failure::new(
                "upload_failed",
                "The store did not take the plugin's source: send it again.",
            ));
        }
        left -= 1;
        let end = offset.saturating_add(chunk).min(size);
        let request = Request::PutBytes {
            path: with_query(&path, &[("offset", Some(offset.to_string()))]),
            bytes: zip[to_index(offset)..to_index(end)].to_vec(),
            content_type: "application/octet-stream",
        };
        match caller.store.send(request).await {
            Ok(answer) => {
                let received = answer["receivedBytes"].as_u64().unwrap_or(end);
                offset = received.clamp(offset, size);
            }
            Err(refusal) if refusal.code.as_deref() == Some("conflict") => {
                match refusal.params.get("reason").map(String::as_str) {
                    Some("offset" | "incomplete") => {
                        let Some(received) = refusal
                            .params
                            .get("receivedBytes")
                            .and_then(|bytes| bytes.parse::<u64>().ok())
                        else {
                            return Err(refused(&refusal));
                        };
                        offset = received.min(size);
                    }
                    Some("busy") => tokio::time::sleep(BUSY_PAUSE).await,
                    _ => return Err(refused(&refusal)),
                }
            }
            Err(refusal) => return Err(refused(&refusal)),
        }
    }
    Ok(())
}

fn to_index(offset: u64) -> usize {
    usize::try_from(offset).unwrap_or(usize::MAX)
}
