//! What an account's conversation view is like right now (`docs/conversation-sync.md`): whether
//! Linux mounted it, what it is made of, and how moving the conversations Linux kept on its own
//! disk into it went.

use std::path::PathBuf;
use std::sync::Arc;
use std::time::Duration;

use cm_guest::RunOpts;
use cm_guest::mounts::{CONVERSATIONS_KEY, CONVERSATIONS_MIGRATION_REPORT, parse_mountinfo};
use cm_vm::{GuestShareLayout, ShareKey, ShareSet};
use serde::Deserialize;

use crate::error::{InstanceError, chain, excerpt};
use crate::machine::Machine;
use crate::runtime::Inner;
use crate::shares::{ShareInputs, SharePlan};
use crate::spec::SessionSharing;

const REPORT_TIMEOUT: Duration = Duration::from_secs(3);
/// What is read of the helper's report; the helper keeps it below that.
pub(crate) const MAX_REPORT_BYTES: usize = 64 * 1024;

/// The conversation view as the last update of the shared folders left it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ConversationMount {
    /// The shared folders were not applied yet in this boot.
    Pending,
    /// Not asked for: conversation sync is off for this account.
    Off,
    Mounted(ConversationLayout),
    /// Asked for but not mounted, so the account uses only its own conversations for now.
    Failed(MountProblem),
}

/// The two halves of a mounted view and the rules that join them.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ConversationLayout {
    /// This computer's Claude Code `projects` folder.
    pub library: PathBuf,
    /// The account's own project folders.
    pub private: PathBuf,
    pub rules: cm_conversations::Rules,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MountProblem {
    pub kind: MountProblemKind,
    /// One line of English for logs and details.
    pub detail: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MountProblemKind {
    /// This computer's conversation folder, or the account's own, cannot be used.
    FolderUnavailable,
    /// The file server did not offer the view, or Linux did not mount it.
    NotMounted,
}

/// How moving the conversations on Linux's own disk into the mounted view goes.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ConversationMove {
    /// Some conversations may not be in the view yet.
    Moving,
    /// Every conversation's record is in the view.
    Done,
    /// Some record could not be moved; it is tried again at the next mount.
    Unfinished,
    /// Linux did not say.
    Unknown,
}

/// How the last move of the disk history into the view went.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MigrationReport {
    /// Files and folders that could not be copied.
    pub failed: u64,
    /// Files that stay on Linux's own disk, because the view holds a different version of them.
    pub diverged: u64,
    /// Nothing is left to be moved.
    pub complete: bool,
    /// Why the move stopped before copying anything.
    pub error: Option<String>,
}

impl MigrationReport {
    /// The helper's JSON summary; `None` for anything else.
    pub fn parse(json: &[u8]) -> Option<Self> {
        let summary = MoveSummary::parse(json)?;
        Some(Self {
            failed: summary.failed,
            diverged: summary.diverged,
            complete: summary.complete,
            error: summary.error,
        })
    }
}

/// All the helper's report counts. It also names files, which nothing here reads.
#[derive(Debug, Default, Deserialize)]
#[serde(default)]
pub(crate) struct MoveSummary {
    pub copied: u64,
    /// Records of which the view had only a part, completed line by line.
    pub joined: u64,
    pub present: u64,
    pub diverged: u64,
    pub failed: u64,
    /// Records of conversations that are not in the view yet.
    pub waiting: Option<u64>,
    pub complete: bool,
    pub error: Option<String>,
}

impl MoveSummary {
    pub(crate) fn parse(json: &[u8]) -> Option<Self> {
        let summary: Self = serde_json::from_slice(json).ok()?;
        Some(Self {
            error: summary.error.map(|error| excerpt(&error)),
            ..summary
        })
    }

    /// Only the records count: a conversation can go on in the view without its side files.
    pub(crate) fn outcome(&self) -> ConversationMove {
        let is_all_there = self.waiting.map_or(self.complete, |waiting| waiting == 0);
        if self.error.is_none() && is_all_there {
            ConversationMove::Done
        } else {
            ConversationMove::Unfinished
        }
    }
}

/// The view while Linux runs.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ConversationStatus {
    pub mount: ConversationMount,
    /// `None` while conversations are being moved, or when the view is not mounted.
    pub migration: Option<MigrationReport>,
}

/// `None` unless Linux runs.
pub(crate) async fn read(inner: &Arc<Inner>) -> Option<ConversationStatus> {
    let machine = inner.ready_machine().ok()?;
    let mount = machine.conversations();
    let migration = match mount {
        ConversationMount::Mounted(_) => migration(&machine).await,
        _ => None,
    };
    Some(ConversationStatus { mount, migration })
}

async fn migration(machine: &Machine) -> Option<MigrationReport> {
    let client = machine.connected_client().await.ok()?;
    let report = format!("{}/{CONVERSATIONS_MIGRATION_REPORT}", machine.user.home);
    let script = format!(
        "head -c {MAX_REPORT_BYTES} -- {}\n",
        cm_guest::quote(&report)
    );
    let options = RunOpts {
        timeout: REPORT_TIMEOUT,
        max_output: MAX_REPORT_BYTES,
        ..RunOpts::default()
    };
    let output = client.run(&script, options).await.ok()?;
    if !output.status.is_success() {
        return None;
    }
    MigrationReport::parse(&output.stdout)
}

/// What an update of the shared folders did with the view. `added` and `mounted` are the
/// errors of exposing the shares and of mounting them in Linux.
pub(crate) async fn after_apply(
    machine: &Machine,
    inputs: &ShareInputs,
    plan: &SharePlan,
    applied: &SharePlan,
    added: Option<&InstanceError>,
    mounted: Option<&InstanceError>,
) -> ConversationMount {
    let SessionSharing::Conversations(_) = inputs.sharing else {
        return ConversationMount::Off;
    };
    if let Some((dir, reason)) = &plan.unusable {
        let detail = format!("{}: {}", dir.name(), chain(reason));
        return failed(MountProblemKind::FolderUnavailable, detail);
    }
    let Some(layout) = layout(applied) else {
        let detail = added.map_or_else(
            || "the file server does not offer the conversations".to_owned(),
            |error| chain(error),
        );
        return failed(MountProblemKind::NotMounted, detail);
    };
    match mounted {
        None => ConversationMount::Mounted(layout),
        // Another folder's mount may have failed while the view's went through.
        Some(error) => {
            if is_mounted_now(machine).await {
                ConversationMount::Mounted(layout)
            } else {
                failed(MountProblemKind::NotMounted, chain(error))
            }
        }
    }
}

/// For an update that stopped before it got to mounting.
pub(crate) fn not_applied(inputs: &ShareInputs, error: &InstanceError) -> ConversationMount {
    match inputs.sharing {
        SessionSharing::Conversations(_) => failed(MountProblemKind::NotMounted, chain(error)),
        _ => ConversationMount::Off,
    }
}

fn failed(kind: MountProblemKind, detail: String) -> ConversationMount {
    ConversationMount::Failed(MountProblem { kind, detail })
}

/// The view a plan of the shares has, if it has one.
pub(crate) fn layout(plan: &SharePlan) -> Option<ConversationLayout> {
    layout_in(&plan.set)
}

/// The view among `shares`, if there is one.
pub(crate) fn layout_in(shares: &ShareSet) -> Option<ConversationLayout> {
    let key = ShareKey::new(CONVERSATIONS_KEY).ok()?;
    let dir = shares.0.get(&key)?;
    let view = dir.conversations.as_ref()?;
    Some(ConversationLayout {
        library: view.library.clone(),
        private: dir.host_path.clone(),
        rules: view.rules.clone(),
    })
}

async fn is_mounted_now(machine: &Machine) -> bool {
    let Ok(client) = machine.connected_client().await else {
        return false;
    };
    let Ok(output) = client
        .run("cat /proc/self/mountinfo", RunOpts::default())
        .await
    else {
        return false;
    };
    let target = format!("{}/.claude/projects", machine.user.home);
    output.status.is_success()
        && is_mounted(
            &output.stdout_text(),
            &machine.shares.guest_mounts(),
            &target,
        )
}

/// Whether the topmost mount at `target` is the conversation share.
fn is_mounted(mountinfo: &str, layout: &GuestShareLayout, target: &str) -> bool {
    let Ok(entries) = parse_mountinfo(mountinfo) else {
        return false;
    };
    let root = format!("/{CONVERSATIONS_KEY}");
    entries
        .iter()
        .rev()
        .find(|entry| entry.mount_point == target)
        .is_some_and(|entry| {
            entry.fs_type == layout.fs_type && entry.source == layout.source && entry.root == root
        })
}

#[cfg(test)]
mod tests {
    use super::*;

    const HOME: &str = "/home/zoe";

    fn layout() -> GuestShareLayout {
        GuestShareLayout {
            fs_type: "virtiofs".into(),
            source: "cm".into(),
            root: "/mnt/cm".into(),
        }
    }

    fn line(id: u32, root: &str, point: &str, fs: &str, source: &str) -> String {
        format!("{id} 1 0:5 {root} {point} rw,relatime shared:1 - {fs} {source} rw\n")
    }

    #[test]
    fn only_the_conversation_share_on_top_counts_as_mounted() {
        let target = format!("{HOME}/.claude/projects");
        let base =
            line(20, "/", "/", "ext4", "/dev/vda1") + &line(30, "/", "/mnt/cm", "virtiofs", "cm");
        let view = line(40, "/conversations", &target, "virtiofs", "cm");
        assert!(is_mounted(&format!("{base}{view}"), &layout(), &target));
        assert!(!is_mounted(&base, &layout(), &target));
        let pool = line(41, "/sessions", &target, "virtiofs", "cm");
        assert!(!is_mounted(&format!("{base}{pool}"), &layout(), &target));
        let covered = line(42, "/", &target, "tmpfs", "tmpfs");
        assert!(
            !is_mounted(&format!("{base}{view}{covered}"), &layout(), &target),
            "something mounted over the view hides it"
        );
        assert!(!is_mounted("not mountinfo", &layout(), &target));
    }

    #[test]
    fn the_helper_summary_says_how_the_move_went() {
        let report = MigrationReport::parse(
            br#"{"seen":9,"copied":6,"present":0,"skipped":0,"diverged":1,"failed":2,"complete":false}"#,
        )
        .unwrap();
        assert_eq!(
            report,
            MigrationReport {
                failed: 2,
                diverged: 1,
                complete: false,
                error: None
            }
        );
        let stopped = MigrationReport::parse(
            br#"{"error":"the disk history and the view are the same folder"}"#,
        )
        .unwrap();
        assert!(!stopped.complete && stopped.error.is_some());
        assert_eq!(
            MigrationReport::parse(b"Traceback (most recent call last)"),
            None
        );
        assert_eq!(MigrationReport::parse(br#"{"failed":-1}"#), None);
    }

    #[test]
    fn a_move_is_done_once_no_record_is_left_behind() {
        let outcome = |json: &str| MoveSummary::parse(json.as_bytes()).unwrap().outcome();
        for done in [
            r#"{"copied":3,"failed":0,"waiting":0,"complete":true}"#,
            // Only files beside the records, or versions the view has its own of.
            r#"{"copied":3,"failed":2,"waiting":0,"complete":false,"left":["-app/x/a.txt"]}"#,
            r#"{"diverged":4,"waiting":0,"complete":true}"#,
            // A helper that does not count them.
            r#"{"copied":3,"complete":true}"#,
        ] {
            assert_eq!(outcome(done), ConversationMove::Done, "{done}");
        }
        for unfinished in [
            r#"{"copied":3,"failed":1,"waiting":1,"complete":false}"#,
            r#"{"error":"Permission denied","complete":false}"#,
            r#"{"error":"Permission denied","waiting":0,"complete":true}"#,
            r#"{"failed":1,"complete":false}"#,
        ] {
            assert_eq!(
                outcome(unfinished),
                ConversationMove::Unfinished,
                "{unfinished}"
            );
        }
    }
}
