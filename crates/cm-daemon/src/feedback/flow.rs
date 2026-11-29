//! The steps the app takes a report through: prepare a draft, add or remove screenshots,
//! submit (or try again), discard.

use std::path::PathBuf;

use base64::Engine;
use base64::engine::general_purpose::STANDARD;
use cm_model::redact::Counts;
use cm_proto::{
    AddFeedbackImage, ApiError, ErrorCode, FeedbackDraft, FeedbackImage, FeedbackImageTarget,
    FeedbackItemKind, FeedbackKind, FeedbackReceipt, FeedbackTarget, MAX_FEEDBACK_DESCRIPTION,
    MAX_FEEDBACK_SUMMARY, MAX_FEEDBACK_TITLE, PrepareFeedback, SubmitFeedback,
};
use serde_json::{Value, json};
use tokio::time::Instant;
use tokio_util::sync::CancellationToken;

use super::upload::{self, NewReport};
use super::{
    Draft, Image, MAX_IMAGES, deliver, gather, images, pack, stage, system, unknown_draft,
};
use crate::daemon::Daemon;

pub(crate) async fn prepare(
    daemon: &Daemon,
    params: PrepareFeedback,
) -> Result<FeedbackDraft, ApiError> {
    if params.summary.len() > MAX_FEEDBACK_SUMMARY {
        return Err(
            ApiError::invalid_request("the summary is too long").with_param("field", "summary")
        );
    }
    let id = uuid::Uuid::new_v4().to_string();
    let dir = daemon.feedback.root.join(&id);
    let staged = gather::gather(daemon, params.summary, &dir).await?;
    let items = staged.iter().map(|staged| staged.item.clone()).collect();
    let folder = dir.join("files").display().to_string();
    let draft = Draft {
        dir,
        created: Instant::now(),
        items: staged,
        images: Vec::new(),
        sent: None,
        sending: None,
    };
    for (dir, sending) in daemon.feedback.insert(id.clone(), draft) {
        if let Some(sending) = sending {
            sending.cancel();
        }
        super::remove_dir_later(dir).await;
    }
    Ok(FeedbackDraft {
        id,
        folder,
        items,
        limits: super::limits(),
    })
}

pub(crate) async fn add_image(
    daemon: &Daemon,
    params: AddFeedbackImage,
) -> Result<FeedbackImage, ApiError> {
    let dir = {
        let drafts = daemon.feedback.lock();
        let draft = drafts
            .get(&params.draft)
            .ok_or_else(|| unknown_draft(&params.draft))?;
        if draft.images.len() >= MAX_IMAGES {
            return Err(
                ApiError::invalid_request("this report has as many images as it can take")
                    .with_param("limit", MAX_IMAGES),
            );
        }
        draft.dir.clone()
    };
    let bytes = match (params.data, params.path) {
        (Some(data), None) => {
            if data.len() as u64 > images::MAX_INPUT_BYTES.div_ceil(3) * 4 {
                return Err(image_too_large());
            }
            STANDARD.decode(data.as_bytes()).map_err(|_| {
                ApiError::invalid_request("the image is not base64").with_param("field", "image")
            })?
        }
        (None, Some(path)) => read_dropped(PathBuf::from(path)).await?,
        _ => {
            return Err(ApiError::invalid_request(
                "give the image's data or its path",
            ));
        }
    };
    let prepared = images::prepare(bytes).await?;
    let id = uuid::Uuid::new_v4().simple().to_string();
    let path = {
        let png = prepared.png.clone();
        let images = dir.join("images");
        let name = format!("{id}.png");
        tokio::task::spawn_blocking(move || stage::write(&images, &name, &png))
            .await
            .map_err(|_| ApiError::internal("the image could not be saved"))?
            .map_err(|_| ApiError::internal("the image could not be saved"))?
    };
    let mut drafts = daemon.feedback.lock();
    let Some(draft) = drafts.get_mut(&params.draft) else {
        let _ = std::fs::remove_file(&path);
        return Err(unknown_draft(&params.draft));
    };
    if draft.images.len() >= MAX_IMAGES {
        let _ = std::fs::remove_file(&path);
        return Err(
            ApiError::invalid_request("this report has as many images as it can take")
                .with_param("limit", MAX_IMAGES),
        );
    }
    draft.images.push(Image {
        id: id.clone(),
        path,
        width: prepared.width,
        height: prepared.height,
        size: prepared.png.len() as u64,
    });
    Ok(FeedbackImage {
        id,
        width: prepared.width,
        height: prepared.height,
        size: prepared.png.len() as u64,
        thumbnail: prepared.thumbnail,
    })
}

/// A file dropped on the window: the person chose it, so a link is followed; size first.
async fn read_dropped(path: PathBuf) -> Result<Vec<u8>, ApiError> {
    if !path.is_absolute() {
        return Err(ApiError::invalid_request(
            "the image's path must be absolute",
        ));
    }
    tokio::task::spawn_blocking(move || {
        let metadata = std::fs::metadata(&path)
            .map_err(|_| ApiError::not_found("image", "the dropped file"))?;
        if !metadata.is_file() {
            return Err(ApiError::invalid_request("the dropped item is not a file")
                .with_param("field", "image"));
        }
        if metadata.len() > images::MAX_INPUT_BYTES {
            return Err(image_too_large());
        }
        std::fs::read(&path).map_err(|_| ApiError::not_found("image", "the dropped file"))
    })
    .await
    .map_err(|_| ApiError::internal("reading the image did not finish"))?
}

fn image_too_large() -> ApiError {
    ApiError::invalid_request("the image is larger than a report takes")
        .with_param("field", "image")
        .with_param("limit", super::megabytes(images::MAX_INPUT_BYTES))
}

pub(crate) async fn remove_image(
    daemon: &Daemon,
    params: FeedbackImageTarget,
) -> Result<(), ApiError> {
    let removed = {
        let mut drafts = daemon.feedback.lock();
        let draft = drafts
            .get_mut(&params.draft)
            .ok_or_else(|| unknown_draft(&params.draft))?;
        let index = draft
            .images
            .iter()
            .position(|image| image.id == params.image);
        index.map(|index| draft.images.remove(index))
    };
    if let Some(image) = removed {
        let _ = tokio::task::spawn_blocking(move || std::fs::remove_file(image.path)).await;
    }
    Ok(())
}

pub(crate) async fn discard(daemon: &Daemon, params: FeedbackTarget) -> Result<(), ApiError> {
    let removed = daemon.feedback.lock().remove(&params.draft);
    if let Some(draft) = removed {
        if let Some(sending) = &draft.sending {
            sending.cancel();
        }
        if let Some(remote) = draft.sent.and_then(|sent| sent.remote)
            && !remote.is_complete
        {
            upload::abandon(daemon, &remote.id).await;
        }
        super::remove_dir_later(draft.dir).await;
    }
    Ok(())
}

pub(crate) async fn submit(
    daemon: &Daemon,
    params: SubmitFeedback,
) -> Result<FeedbackReceipt, ApiError> {
    let title = params.title.trim().to_owned();
    let description = params.description.trim_end().to_owned();
    check_text(&title, &description)?;
    if !daemon.auth.is_signed_in() {
        return Err(ApiError::new(
            ErrorCode::AuthRequired,
            "sign in to Claude Manager first",
        ));
    }
    let instances = super::accounts(daemon).await?;
    let account = match params.instance {
        Some(id) => Some(upload::AccountRef {
            id: id.to_string(),
            name: super::account_name(&instances, id)
                .ok_or_else(|| ApiError::not_found("instance", id))?,
        }),
        None => None,
    };
    let os = tokio::task::spawn_blocking(cm_platform::os_version)
        .await
        .unwrap_or_default();
    let report = NewReport {
        kind: match params.kind {
            FeedbackKind::Bug => "bug",
            FeedbackKind::Suggestion => "suggestion",
        },
        title,
        description,
        account,
        system: upload::SystemRef {
            os: os.clone(),
            arch: std::env::consts::ARCH.to_owned(),
            language: system::language(daemon),
        },
        bundle: None,
    };
    let plan = plan(daemon, &params, report, &os)?;
    let draft_id = params.draft.clone();
    let cancel = plan.cancel.clone();
    let (result, sent) = deliver::run(daemon, &draft_id, plan).await;
    let (finished, orphan) = {
        let mut drafts = daemon.feedback.lock();
        if result.is_ok() {
            (drafts.remove(&draft_id).map(|draft| draft.dir), None)
        } else if let Some(draft) = drafts.get_mut(&draft_id) {
            draft.sending = None;
            draft.sent = sent;
            (None, None)
        } else {
            // Discarded while sending: the server's unfinished copy goes too.
            (None, sent.and_then(|sent| sent.remote))
        }
    };
    if let Some(dir) = finished {
        super::remove_dir_later(dir).await;
    }
    if let Some(remote) = orphan.filter(|remote| !remote.is_complete) {
        upload::abandon(daemon, &remote.id).await;
    }
    if cancel.is_cancelled() && result.is_err() {
        return Err(ApiError::new(
            ErrorCode::Cancelled,
            "sending the report was stopped",
        ));
    }
    result
}

fn check_text(title: &str, description: &str) -> Result<(), ApiError> {
    let title_chars = title.chars().count();
    if title_chars == 0 || title_chars > MAX_FEEDBACK_TITLE || title.chars().any(char::is_control) {
        return Err(
            ApiError::invalid_request("the title must be 1–120 characters on one line")
                .with_param("field", "title"),
        );
    }
    if description.chars().count() > MAX_FEEDBACK_DESCRIPTION
        || description
            .chars()
            .any(|c| c.is_control() && !matches!(c, '\n' | '\t' | '\r'))
    {
        return Err(ApiError::invalid_request(
            "the description is too long or holds control characters",
        )
        .with_param("field", "description"));
    }
    Ok(())
}

/// Checks the choice against the draft and marks it as sending.
fn plan(
    daemon: &Daemon,
    params: &SubmitFeedback,
    report: NewReport,
    os: &str,
) -> Result<deliver::Plan, ApiError> {
    let mut drafts = daemon.feedback.lock();
    let draft = drafts
        .get_mut(&params.draft)
        .ok_or_else(|| unknown_draft(&params.draft))?;
    if draft.sending.is_some() {
        return Err(ApiError::new(
            ErrorCode::Busy,
            "this report is being sent already",
        ));
    }
    let mut entries = Vec::new();
    let mut listed = Vec::new();
    let mut counts = Counts::default();
    for name in &params.items {
        let staged = draft
            .items
            .iter()
            .find(|staged| &staged.item.name == name)
            .ok_or_else(|| ApiError::not_found("feedback item", name))?;
        if staged.item.kind == FeedbackItemKind::CrashDump && !params.include_crash_dumps {
            return Err(
                ApiError::invalid_request("raw crash dumps need the person's consent")
                    .with_param("field", "includeCrashDumps"),
            );
        }
        if entries
            .iter()
            .any(|entry: &pack::Entry| &entry.name == name)
        {
            continue;
        }
        counts.merge(&staged.counts);
        listed.push(deliver::listing(staged));
        entries.push(pack::Entry {
            name: name.clone(),
            path: staged.path.clone(),
            is_compressed: false,
        });
    }
    let mut pictures = Vec::new();
    for (index, id) in params.images.iter().enumerate().take(MAX_IMAGES) {
        let image = draft
            .images
            .iter()
            .find(|image| &image.id == id)
            .ok_or_else(|| ApiError::not_found("feedback image", id))?;
        let name = format!("images/{:02}.png", index + 1);
        pictures.push(
            json!({"path": name, "width": image.width, "height": image.height, "size": image.size}),
        );
        entries.push(pack::Entry {
            name,
            path: image.path.clone(),
            is_compressed: true,
        });
    }
    let mut manifest = pack::manifest_head(report.kind, os);
    manifest["items"] = Value::Array(listed);
    manifest["images"] = Value::Array(pictures);
    manifest["redactions"] = deliver::redaction_totals(&counts);
    let fingerprint = json!({
        "kind": report.kind, "title": report.title, "description": report.description,
        "account": report.account.as_ref().map(|account| &account.id),
        "items": params.items, "images": params.images,
    })
    .to_string();
    let cancel = CancellationToken::new();
    draft.sending = Some(cancel.clone());
    Ok(deliver::Plan {
        entries,
        manifest,
        fingerprint,
        report,
        dir: draft.dir.clone(),
        cancel,
        sent: draft.sent.clone(),
    })
}
