//! Reports the Claude Code in an account's Linux sends by itself with the built-in
//! `cm-feedback` MCP server (`docs/feedback.md`〈Claude 自己送出的回報〉). The person chose
//! direct sending, so this side keeps it safe: only Claude Manager's own problems and ideas
//! (the tool's description says so), the text cleaned like logs, logs only as the report form
//! would attach them for that account, a few reports an hour and a day, the same summary once
//! a day, and every report kept here and announced so the person sees exactly what went.

mod ledger;
mod limits;
mod pipeline;
mod request;
mod screenshots;
mod tool;

use std::sync::{Arc, Mutex, OnceLock, PoisonError};

use async_trait::async_trait;
use cm_model::redact::{Known, REPORT_LINE_CHARS, Scrubber};
use cm_model::{InstanceId, Language};
use cm_proto::{
    ApiError, ClaudeFeedback, ClaudeFeedbackSummary, ClaudeFeedbackTarget, Event, FeedbackItem,
    FeedbackKind,
};
use jiff::Timestamp;
use serde_json::{Value, json};

use self::ledger::{ImageRecord, Ledger, Record};
use self::limits::{Earlier, Limiter};
pub(crate) use self::pipeline::DaemonPipeline;
pub(crate) use self::screenshots::Picture;
pub(crate) use self::tool::{ALLOW_RULE, Caller, SERVER_ID, SERVER_NAME, serve};
#[cfg(all(feature = "fake", unix))]
pub(crate) use self::tool::{Session, definitions};
use crate::events::EventBus;
use crate::mcp::Launcher;

/// The daemon's side of sending: in production the daemon itself, in tests a stand-in.
#[async_trait]
pub(crate) trait Pipeline: Send + Sync + 'static {
    /// Why `instance`'s Claude may not send now (signed out, the server turned off for the
    /// account), checked before anything is read.
    async fn refusal(&self, instance: InstanceId) -> Option<String>;

    /// What the text is cleaned against, the language its headings are in, and the
    /// account's name.
    async fn context(&self, instance: InstanceId) -> Result<Context, String>;

    /// Gathers the logs when asked, packs and uploads; the error is for Claude to read.
    async fn deliver(&self, outgoing: Outgoing) -> Result<Delivered, String>;
}

pub(crate) struct Context {
    pub(crate) known: Known,
    pub(crate) language: Language,
    pub(crate) account: String,
}

pub(crate) struct Outgoing {
    pub(crate) instance: InstanceId,
    pub(crate) account: String,
    pub(crate) kind: FeedbackKind,
    pub(crate) title: String,
    pub(crate) description: String,
    pub(crate) pictures: Vec<Picture>,
    pub(crate) include_logs: bool,
}

#[derive(Debug, Clone)]
pub(crate) struct Delivered {
    pub(crate) reference: String,
    /// The files attached, as listed in the report.
    pub(crate) items: Vec<FeedbackItem>,
}

pub(crate) struct ClaudeReports {
    ledger: Ledger,
    limiter: Mutex<Limiter>,
    events: EventBus,
    pipeline: OnceLock<Arc<dyn Pipeline>>,
}

impl std::fmt::Debug for ClaudeReports {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter
            .debug_struct("ClaudeReports")
            .finish_non_exhaustive()
    }
}

impl ClaudeReports {
    /// Reports kept under `root`, announced on `events`.
    pub(crate) fn new(root: std::path::PathBuf, events: EventBus) -> Arc<Self> {
        Arc::new(Self {
            ledger: Ledger::new(root),
            limiter: Mutex::default(),
            events,
            pipeline: OnceLock::new(),
        })
    }

    pub(crate) fn bind(&self, pipeline: Arc<dyn Pipeline>) {
        let _ = self.pipeline.set(pipeline);
    }

    /// `feedback.claudeList`.
    pub(crate) async fn list(self: &Arc<Self>) -> Result<Vec<ClaudeFeedbackSummary>, ApiError> {
        let this = Arc::clone(self);
        tokio::task::spawn_blocking(move || {
            this.ledger
                .list()
                .iter()
                .map(Record::summary)
                .collect::<Vec<_>>()
        })
        .await
        .map_err(|_| ApiError::internal("the reports could not be read"))
    }

    /// `feedback.claudeGet`.
    pub(crate) async fn get(
        self: &Arc<Self>,
        params: ClaudeFeedbackTarget,
    ) -> Result<ClaudeFeedback, ApiError> {
        let this = Arc::clone(self);
        let id = params.id.clone();
        tokio::task::spawn_blocking(move || this.ledger.get(&id))
            .await
            .map_err(|_| ApiError::internal("the report could not be read"))?
            .ok_or_else(|| ApiError::not_found("report", &params.id))
    }

    /// Forgets every report, as removing all data does.
    pub(crate) async fn forget_all(self: &Arc<Self>) {
        let this = Arc::clone(self);
        let _ = tokio::task::spawn_blocking(move || {
            let mut limiter = this.limiter.lock().unwrap_or_else(PoisonError::into_inner);
            this.ledger.clear();
            *limiter = Limiter::default();
        })
        .await;
    }

    /// One `submit_feedback` call of `instance`'s Claude, working in `cwd` in Linux. Once
    /// admitted, the report is sent and kept even if the call is cancelled meanwhile.
    pub(crate) async fn submit(
        self: &Arc<Self>,
        instance: InstanceId,
        cwd: &str,
        launcher: Arc<dyn Launcher>,
        arguments: Value,
    ) -> Result<Value, String> {
        let request = request::parse(arguments, cwd)?;
        let pipeline = Arc::clone(
            self.pipeline
                .get()
                .ok_or("Claude Manager is starting up; try again in a minute")?,
        );
        if let Some(refusal) = pipeline.refusal(instance).await {
            return Err(refusal);
        }
        let key = request.summary_key();
        self.admit(instance, &key, false).await?;
        // A screenshot Claude got wrong is its mistake to fix, not a try that counts.
        let pictures = screenshots::prepare(&launcher, &request.screenshots).await?;
        let reservation = self.admit(instance, &key, true).await?;
        let this = Arc::clone(self);
        tokio::spawn(async move {
            let outcome = this
                .send(instance, &request, pictures, pipeline.as_ref())
                .await;
            this.finish(reservation, instance, key, outcome).await
        })
        .await
        .map_err(|_| "Claude Manager could not finish sending the report".to_owned())?
    }

    /// Checks the limits for a report of `instance`; with `is_reserving`, also holds its place.
    async fn admit(
        self: &Arc<Self>,
        instance: InstanceId,
        key: &str,
        is_reserving: bool,
    ) -> Result<u64, String> {
        let this = Arc::clone(self);
        let key = key.to_owned();
        tokio::task::spawn_blocking(move || {
            let mut limiter = this.limiter.lock().unwrap_or_else(PoisonError::into_inner);
            if !limiter.is_loaded() {
                let earlier = this
                    .ledger
                    .list()
                    .into_iter()
                    .map(|record| Earlier {
                        instance: record.instance,
                        at: record.sent_at,
                        key: record.summary_key,
                        reference: record.reference,
                    })
                    .collect();
                limiter.load(earlier);
            }
            let now = Timestamp::now();
            let admitted = if is_reserving {
                limiter.reserve(instance, &key, now)
            } else {
                limiter.check(instance, &key, now).map(|()| 0)
            };
            admitted.map_err(|refused| refused.message(now))
        })
        .await
        .map_err(|_| "Claude Manager could not check its limits".to_owned())?
    }

    async fn send(
        &self,
        instance: InstanceId,
        request: &request::Request,
        pictures: Vec<Picture>,
        pipeline: &dyn Pipeline,
    ) -> Result<Sent, String> {
        let context = pipeline.context(instance).await?;
        let scrubber = Scrubber::new(&context.known, REPORT_LINE_CHARS);
        let (title, description) = request.compose(&scrubber, context.language, &context.account);
        let delivered = pipeline
            .deliver(Outgoing {
                instance,
                account: context.account.clone(),
                kind: request.kind,
                title: title.clone(),
                description: description.clone(),
                pictures: pictures.clone(),
                include_logs: request.include_logs,
            })
            .await?;
        Ok(Sent {
            kind: request.kind,
            title,
            description,
            account: context.account,
            pictures,
            delivered,
        })
    }

    /// Settles the reservation, keeps and announces a sent report, and words the answer.
    async fn finish(
        self: &Arc<Self>,
        reservation: u64,
        instance: InstanceId,
        key: String,
        outcome: Result<Sent, String>,
    ) -> Result<Value, String> {
        let sent = match outcome {
            Ok(sent) => sent,
            Err(error) => {
                self.limiter
                    .lock()
                    .unwrap_or_else(PoisonError::into_inner)
                    .finish(reservation, None);
                tracing::info!(%instance, "Claude's report was not sent");
                return Err(error);
            }
        };
        let reference = sent.delivered.reference.clone();
        let now = Timestamp::now();
        let left = {
            let mut limiter = self.limiter.lock().unwrap_or_else(PoisonError::into_inner);
            limiter.finish(reservation, Some(reference.clone()));
            limiter.allowance(instance, now)
        };
        let record = Record {
            format: 1,
            id: uuid::Uuid::new_v4().to_string(),
            reference: reference.clone(),
            kind: sent.kind,
            title: sent.title,
            description: sent.description,
            instance,
            account: sent.account,
            sent_at: now,
            summary_key: key,
            items: sent.delivered.items,
            images: sent
                .pictures
                .iter()
                .map(|picture| ImageRecord {
                    width: picture.width,
                    height: picture.height,
                    size: picture.png.len() as u64,
                })
                .collect(),
        };
        let summary = record.summary();
        let this = Arc::clone(self);
        let kept =
            tokio::task::spawn_blocking(move || this.ledger.save(&record, &sent.pictures)).await;
        if !matches!(kept, Ok(Ok(_))) {
            tracing::warn!(%instance, "could not keep a copy of the report Claude sent");
        }
        tracing::info!(%instance, %reference, "Claude sent a report");
        self.events
            .publish(Event::FeedbackClaudeSent(Box::new(summary.clone())));
        Ok(json!({
            "sent": true,
            "reference": reference,
            "attached": {"files": summary.items, "screenshots": summary.images},
            "left": {
                "thisAccount": {"reports": left.account.left, "oneMoreAfter": left.account.next},
                "allAccounts": {"reports": left.all.left, "oneMoreAfter": left.all.next},
            },
            "message": format!(
                "Sent to the Claude Manager team as report {reference}. The user was notified and can see exactly what was sent in Claude Manager. Tell the user it was sent and give them the report number. {}",
                left.message(now)
            ),
        }))
    }
}

struct Sent {
    kind: FeedbackKind,
    title: String,
    description: String,
    account: String,
    pictures: Vec<Picture>,
    delivered: Delivered,
}
