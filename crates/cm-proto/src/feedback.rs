//! Bug reports and suggestions sent to the Claude Manager server, with the diagnostics the
//! person chose to attach (`docs/feedback.md`).

use cm_model::InstanceId;
use jiff::Timestamp;
use serde::{Deserialize, Serialize};

/// The longest title, in characters.
pub const MAX_FEEDBACK_TITLE: usize = 120;
/// The longest description, in characters.
pub const MAX_FEEDBACK_DESCRIPTION: usize = 20_000;
/// The longest diagnostic summary the app hands over, in bytes.
pub const MAX_FEEDBACK_SUMMARY: usize = 16 * 1024;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub enum FeedbackKind {
    Bug,
    Suggestion,
}

/// `feedback.prepare`: gathers, cleans and lists what could be attached.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct PrepareFeedback {
    /// The app's "diagnostic info" text, attached as `diagnostics.txt`.
    pub summary: String,
}

/// What a report could carry. Nothing leaves the computer until `feedback.submit`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct FeedbackDraft {
    pub id: String,
    /// Where the cleaned copies are, for the person to look at before sending.
    pub folder: String,
    pub items: Vec<FeedbackItem>,
    pub limits: FeedbackLimits,
}

/// One file that can be attached, already cleaned of secrets.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct FeedbackItem {
    /// Its path in the report, such as `logs/daemon/daemon.2026-11-16.log`; also its id.
    pub name: String,
    pub kind: FeedbackItemKind,
    /// Bytes as it would be sent.
    #[cfg_attr(feature = "ts", ts(type = "number"))]
    pub size: u64,
    /// The account it belongs to.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts", ts(optional))]
    pub instance: Option<InstanceId>,
    /// The day it was last written, `YYYY-MM-DD` in this computer's time zone.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts", ts(optional))]
    pub date: Option<String>,
    /// For crash reports and dumps: the program that ended.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts", ts(optional))]
    pub process: Option<String>,
    /// Only the newest part is kept.
    pub truncated: bool,
    /// How many addresses, tokens and the like were masked.
    pub redactions: u32,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub enum FeedbackItemKind {
    /// The app's diagnostic info.
    Summary,
    /// Versions, system and account states.
    System,
    /// How many files this Mac had open against its limit lately, and which programs held the
    /// most at the peak (`system-files.json`).
    SystemFiles,
    /// The system check.
    Doctor,
    DaemonLog,
    AppLog,
    /// The account's Linux console (boot and kernel messages).
    LinuxConsole,
    /// The account's Linux helper log.
    LinuxHelper,
    BrowserLog,
    /// A crash report the system wrote: text, without memory.
    CrashReport,
    /// A raw crash dump: may hold memory, such as web page content. Sent only when
    /// `includeCrashDumps` says so.
    CrashDump,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct FeedbackLimits {
    /// The whole compressed report.
    #[cfg_attr(feature = "ts", ts(type = "number"))]
    pub max_bundle_bytes: u64,
    pub max_images: u32,
    /// One image, as given.
    #[cfg_attr(feature = "ts", ts(type = "number"))]
    pub max_image_bytes: u64,
    pub max_title_chars: u32,
    pub max_description_chars: u32,
}

/// `feedback.addImage`: exactly one of `data` (base64 of a PNG or JPEG the app read) and
/// `path` (a file dropped on the window).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct AddFeedbackImage {
    pub draft: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts", ts(optional))]
    pub data: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts", ts(optional))]
    pub path: Option<String>,
}

/// An attached image, re-encoded as PNG without its metadata.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct FeedbackImage {
    pub id: String,
    pub width: u32,
    pub height: u32,
    #[cfg_attr(feature = "ts", ts(type = "number"))]
    pub size: u64,
    /// A small PNG `data:` URL to show it with.
    pub thumbnail: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct FeedbackImageTarget {
    pub draft: String,
    pub image: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct FeedbackTarget {
    pub draft: String,
}

/// `feedback.submit`. Sending the same draft again after a failure picks the upload up where
/// it stopped, as long as nothing else changed.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct SubmitFeedback {
    pub draft: String,
    pub kind: FeedbackKind,
    pub title: String,
    pub description: String,
    /// The account the report is about.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts", ts(optional))]
    pub instance: Option<InstanceId>,
    /// Names of the draft's items to attach.
    pub items: Vec<String>,
    /// Ids of the draft's images to attach.
    pub images: Vec<String>,
    /// The person agreed to send raw crash dumps; without it they are refused.
    pub include_crash_dumps: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct FeedbackReceipt {
    pub id: String,
    /// What support asks for, such as `K7M2Q9XD`.
    pub reference: String,
}

/// Data of the `feedback.progress` event, at most four a second while a report is sent.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct FeedbackProgress {
    pub draft: String,
    pub phase: FeedbackPhase,
    #[cfg_attr(feature = "ts", ts(type = "number"))]
    pub sent_bytes: u64,
    #[cfg_attr(feature = "ts", ts(type = "number"))]
    pub total_bytes: u64,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub enum FeedbackPhase {
    /// Compressing the chosen files.
    Packing,
    Uploading,
    /// The server checks what arrived.
    Finishing,
}

/// A report the Claude Code in an account's Linux sent by itself with the built-in
/// `cm-feedback` tool, as this computer remembers it. Data of `feedback.claudeSent` and an
/// entry of `feedback.claudeList`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct ClaudeFeedbackSummary {
    /// This computer's id for it, for `feedback.claudeGet`.
    pub id: String,
    /// What support asks for, such as `K7M2Q9XD`.
    pub reference: String,
    pub kind: FeedbackKind,
    pub title: String,
    /// The account whose Claude sent it.
    pub instance: InstanceId,
    /// That account's name when it was sent.
    pub account: String,
    pub sent_at: Timestamp,
    /// Log and diagnostic files attached.
    pub items: u32,
    pub images: u32,
}

/// `feedback.claudeGet`: exactly what was sent.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct ClaudeFeedback {
    pub summary: ClaudeFeedbackSummary,
    /// The description as the server got it.
    pub description: String,
    /// The attached files, cleaned as they were sent.
    pub items: Vec<FeedbackItem>,
    pub images: Vec<ClaudeFeedbackImage>,
}

/// A screenshot as it was sent: a PNG without metadata.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct ClaudeFeedbackImage {
    pub width: u32,
    pub height: u32,
    #[cfg_attr(feature = "ts", ts(type = "number"))]
    pub size: u64,
    /// A JPEG `data:` URL at most 1600 pixels across, to show it with.
    pub preview: String,
    /// The PNG that was sent, on this computer.
    pub path: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct ClaudeFeedbackTarget {
    pub id: String,
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    #[test]
    fn items_and_submissions_have_the_documented_shape() {
        let item = FeedbackItem {
            name: "logs/daemon/daemon.2026-11-16.log".into(),
            kind: FeedbackItemKind::DaemonLog,
            size: 12,
            instance: None,
            date: Some("2026-11-16".into()),
            process: None,
            truncated: true,
            redactions: 2,
        };
        assert_eq!(
            serde_json::to_value(&item).unwrap(),
            json!({"name": "logs/daemon/daemon.2026-11-16.log", "kind": "daemonLog", "size": 12,
                   "date": "2026-11-16", "truncated": true, "redactions": 2})
        );
        let submit: SubmitFeedback = serde_json::from_value(json!({
            "draft": "d", "kind": "bug", "title": "t", "description": "",
            "items": ["system.json"], "images": [], "includeCrashDumps": false
        }))
        .unwrap();
        assert_eq!(submit.kind, FeedbackKind::Bug);
        assert!(submit.instance.is_none());
        assert!(
            serde_json::from_value::<SubmitFeedback>(json!({
                "draft": "d", "kind": "bug", "title": "t", "description": "", "items": [],
                "images": [], "includeCrashDumps": false, "extra": 1
            }))
            .is_err()
        );
    }
}
