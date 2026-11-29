//! What an account's conversation view is like right now (`docs/conversation-sync.md`): whether
//! Linux mounted it, what it is made of, and how moving the conversations Linux kept on its own
//! disk into it went.

use std::path::PathBuf;
use std::sync::Arc;
use std::time::Duration;

use cm_guest::RunOpts;
use cm_guest::mounts::{CONVERSATIONS_KEY, CONVERSATIONS_MIGRATION_REPORT, parse_mountinfo};
use cm_vm::{GuestShareLayout, ShareKey};
use serde::Deserialize;

use crate::error::{InstanceError, chain, excerpt};
use crate::machine::Machine;
use crate::runtime::Inner;
use crate::shares::{ShareInputs, SharePlan};
use crate::spec::SessionSharing;

const REPORT_TIMEOUT: Duration = Duration::from_secs(3);
const MAX_REPORT_BYTES: usize = 4096;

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

/// How the last move of the disk history into the view went.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MigrationReport {
    /// Files and folders that could not be copied.
    pub failed: u64,
    /// Everything was moved; the move is not done again.
    pub complete: bool,
    /// Why the move stopped before copying anything.
    pub error: Option<String>,
}

impl MigrationReport {
    /// The helper's JSON summary; `None` for anything else.
    pub fn parse(json: &[u8]) -> Option<Self> {
        #[derive(Deserialize)]
        struct Summary {
            #[serde(default)]
            failed: u64,
            #[serde(default)]
            complete: bool,
            #[serde(default)]
            error: Option<String>,
        }
        let summary: Summary = serde_json::from_slice(json).ok()?;
        Some(Self {
            failed: summary.failed,
            complete: summary.complete,
            error: summary.error.map(|error| excerpt(&error)),
        })
    }
}

/// The view while Linux runs.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ConversationStatus {
    pub mount: ConversationMount,
    /// `None` before the move finished once, or when the view is not mounted.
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
    let SessionSharing::Conversations(id) = inputs.sharing else {
        return ConversationMount::Off;
    };
    let own = inputs.paths.private_conversations(id);
    if let Some((_, reason)) = plan.skipped.iter().find(|(path, _)| *path == own) {
        return failed(MountProblemKind::FolderUnavailable, chain(reason));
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

fn layout(plan: &SharePlan) -> Option<ConversationLayout> {
    let key = ShareKey::new(CONVERSATIONS_KEY).ok()?;
    let dir = plan.set.0.get(&key)?;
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
}
