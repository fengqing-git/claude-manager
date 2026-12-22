//! Which Mac folders the VM sees, and where Linux mounts them.
//!
//! Keys: `p-<12 hex>` per project (hash of path and read-only flag, so a
//! change produces a new key and a fresh bind instead of a stale one),
//! `sessions` for the shared conversation pool, `sessions-mac` for the Mac's
//! own conversations. Keys come from the daemon's canonical paths alone, so
//! what to withdraw is known without touching any folder.

use std::collections::BTreeSet;
#[cfg(unix)]
use std::os::unix::ffi::OsStrExt;
use std::path::{Path, PathBuf};
use std::time::Duration;

use cm_guest::mounts::{BindMount, DesiredMounts, MountOwner, ShareRoot};
use cm_vm::{GuestShareLayout, ShareKey, ShareSet, SharedDir};
use sha2::{Digest, Sha256};
use tokio::time::Instant;

use crate::conversation_dirs::ConversationDir;
use crate::error::{InstanceError, Result};
use crate::folder_checks;
use crate::folder_looks::Waiting;
use crate::folder_rules::FolderRules;
use crate::hidden_folders;
use crate::project_path::Rejection;
use crate::spec::{DataPaths, Project, SessionSharing};
use crate::store::UserRecord;

const POOL_KEY: &str = "sessions";
const MAC_SESSIONS_KEY: &str = "sessions-mac";
const HOST_PROJECTS_KEY: &str = "sessions-projects";
const CONVERSATIONS_KEY: &str = "conversations";

/// How long the folders of the conversations are waited for as Linux is launched, beside the
/// checks of the projects. A look that takes longer goes on while Linux starts.
pub(crate) const VIEW_LAUNCH_LIMIT: Duration = Duration::from_secs(5);
/// The same once Linux is up, just before its folders are mounted: the longest a folder that
/// does not answer can hold up a boot. The look that began at the launch goes on while Linux
/// starts. A folder that answered meanwhile is mostly looked at once more, since answers are not
/// kept for long, but as a rule only the first look is slow.
pub(crate) const VIEW_BOOT_LIMIT: Duration = Duration::from_secs(10);
/// The same for a change while Linux runs. Folders that take longer are mounted once they
/// answer (`late_folders`).
pub(crate) const VIEW_LIVE_LIMIT: Duration = Duration::from_secs(5);
/// The same while the view is mounted. Taking it away sends what every running Claude Code
/// writes back to Linux's own disk, so a folder that is only slow gets more time. One that does
/// not come back has to go, or nothing could be written down at all.
pub(crate) const VIEW_MOUNTED_LIMIT: Duration = Duration::from_secs(15);

/// Everything one apply needs, captured at one moment.
#[derive(Debug, Clone)]
pub(crate) struct ShareInputs {
    pub projects: Vec<Project>,
    pub sharing: SessionSharing,
    pub paths: DataPaths,
    pub rules: FolderRules,
    /// What the running VM hides inside shared folders; `None` for a VM yet to start, which
    /// gets the list of `rules`.
    pub hidden: Option<Vec<PathBuf>>,
    /// The Linux user's home, once known. Accounts made by older versions have it at the Mac
    /// home's path, so that folder and those above it would cover it.
    pub guest_home: Option<String>,
}

/// What the helper exposes and how Linux binds it.
#[derive(Debug, Default)]
pub(crate) struct SharePlan {
    pub set: ShareSet,
    pub binds: Vec<BindMount>,
    pub sessions_key: Option<String>,
    pub session_files: Vec<cm_guest::mounts::SessionFile>,
    /// Projects left out (gone, replaced, no longer allowed) with the reason.
    pub skipped: Vec<(PathBuf, Rejection)>,
    /// The projects of `skipped` whose folder failed its check, and may pass it later.
    pub missing: Vec<Project>,
    /// The folder that keeps the conversations from being shared, and why.
    pub unusable: Option<(ConversationDir, Rejection)>,
}

impl SharePlan {
    /// One line about each folder left out.
    pub(crate) fn refusals(&self) -> Vec<String> {
        let mut lines: Vec<String> = self
            .skipped
            .iter()
            .map(|(path, reason)| format!("{} is not shared: {reason}", path.display()))
            .collect();
        if let Some((dir, reason)) = &self.unusable {
            lines.push(format!("{} is not shared: {reason}", dir.name()));
        }
        lines
    }

    /// The part of the plan the helper actually exposes.
    pub(crate) fn within(&self, applied: &ShareSet) -> Self {
        let is_applied =
            |key: &str| ShareKey::new(key).is_ok_and(|key| applied.0.contains_key(&key));
        Self {
            set: retain(&self.set, &applied.0.keys().cloned().collect()),
            binds: self
                .binds
                .iter()
                .filter(|bind| is_applied(&bind.key))
                .cloned()
                .collect(),
            sessions_key: self.sessions_key.clone().filter(|key| is_applied(key)),
            session_files: if is_applied(HOST_PROJECTS_KEY) {
                self.session_files.clone()
            } else {
                Vec::new()
            },
            skipped: Vec::new(),
            missing: Vec::new(),
            unusable: None,
        }
    }
}

/// The keys the settings ask for. Pure: removals never wait on a folder.
pub(crate) fn wanted_keys(inputs: &ShareInputs) -> BTreeSet<ShareKey> {
    let mut keys: BTreeSet<ShareKey> = inputs
        .projects
        .iter()
        .map(|project| project_key(&project.path, project.read_only))
        .collect();
    if let Some(sessions) = sessions_share(inputs) {
        keys.insert(ShareKey::new(sessions.key).expect("constant share keys are valid"));
    }
    keys
}

/// Only the shares whose key is in `wanted`.
pub(crate) fn retain(current: &ShareSet, wanted: &BTreeSet<ShareKey>) -> ShareSet {
    ShareSet(
        current
            .0
            .iter()
            .filter(|(key, _)| wanted.contains(*key))
            .map(|(key, dir)| (key.clone(), dir.clone()))
            .collect(),
    )
}

/// Fails on a folder that may not be shared, is no longer the one chosen, or
/// overlaps another (the same folder, or one inside the other); used when settings
/// change. Overlapping binds would stack mounts inside Linux, and removing the
/// outer one would leave the inner one reachable.
pub(crate) async fn validate_projects(projects: &[Project], rules: &FolderRules) -> Result<()> {
    let invalid = |project: &Project, reason| InstanceError::InvalidProject {
        path: project.path.clone(),
        reason,
    };
    let mut accepted: Vec<PathBuf> = Vec::with_capacity(projects.len());
    for project in projects {
        if let Some(other) = overlapping(&accepted, &project.path) {
            return Err(invalid(project, Rejection::Overlaps(other.to_owned())));
        }
        accepted.push(project.path.clone());
    }
    folder_checks::forget(projects);
    let checked = folder_checks::verify_projects(projects, rules).await;
    for (project, result) in projects.iter().zip(checked) {
        result.map_err(|reason| invalid(project, reason))?;
    }
    Ok(())
}

/// A folder in `folders` that is `path`, contains it, or lies inside it.
fn overlapping<'a>(folders: &'a [PathBuf], path: &Path) -> Option<&'a Path> {
    folders
        .iter()
        .find(|folder| folder.starts_with(path) || path.starts_with(folder))
        .map(PathBuf::as_path)
}

/// Checks every project's folder and, beside them, for at most `view_limit`, those of the
/// conversations, which are created if needed.
pub(crate) async fn plan(inputs: &ShareInputs, view_limit: Duration) -> SharePlan {
    let view_deadline = Instant::now() + view_limit;
    let sessions = sessions_share(inputs).map(|sessions| (sessions.begin(), sessions));
    let checked = folder_checks::verify_projects(&inputs.projects, &inputs.rules).await;
    let mut plan = SharePlan::default();
    // The shared folders a conversation view takes from the library.
    let mut folders = Vec::new();
    for (project, result) in inputs.projects.iter().zip(checked) {
        let canonical = match result {
            Ok(canonical) => canonical,
            Err(reason) => {
                plan.skipped.push((project.path.clone(), reason));
                plan.missing.push(project.clone());
                continue;
            }
        };
        if let Some(hidden) = &inputs.hidden
            && hidden_folders::would_show(&canonical, inputs.rules.protected(), hidden)
        {
            plan.skipped
                .push((project.path.clone(), Rejection::NeedsRestart));
            continue;
        }
        #[cfg(unix)]
        let guest_target = canonical.clone();
        #[cfg(windows)]
        let guest_target = match crate::guest_path::from_host(&canonical) {
            Some(path) => path,
            None => {
                plan.skipped
                    .push((project.path.clone(), Rejection::NoLinuxPath));
                continue;
            }
        };
        let Some(target) = guest_target.to_str().map(str::to_owned) else {
            plan.skipped
                .push((project.path.clone(), Rejection::NotUtf8));
            continue;
        };
        if let Some(home) = &inputs.guest_home
            && Path::new(home).starts_with(&guest_target)
        {
            let reason = Rejection::CoversLinux(home.clone());
            plan.skipped.push((project.path.clone(), reason));
            continue;
        }
        // Settings are checked for overlaps, but a folder can be skipped and come back.
        let planned: Vec<PathBuf> = plan
            .binds
            .iter()
            .map(|bind| PathBuf::from(&bind.target))
            .collect();
        if let Some(other) = overlapping(&planned, &guest_target) {
            let reason = Rejection::Overlaps(other.to_owned());
            plan.skipped.push((project.path.clone(), reason));
            continue;
        }
        let key = project_key(&canonical, project.read_only);
        folders.extend(conversation_folder(&canonical));
        plan.binds.push(BindMount {
            key: key.as_str().to_owned(),
            target,
            read_only: project.read_only,
        });
        plan.set.0.insert(
            key,
            SharedDir {
                host_path: canonical,
                read_only: project.read_only,
                conversations: None,
            },
        );
    }
    if let Some((looks, sessions)) = sessions {
        let key = sessions.key;
        match sessions.usable(looks, view_deadline).await {
            Ok((canonical, library)) => {
                let conversations = match (library, inputs.sharing) {
                    (Some(library), SessionSharing::Conversations(id)) => {
                        Some(cm_vm::ConversationView {
                            library,
                            rules: cm_conversations::Rules::new(folders),
                            origin_log: inputs.paths.conversation_origins(id),
                            account: id.to_string(),
                        })
                    }
                    _ => None,
                };
                plan.set.0.insert(
                    ShareKey::new(key).expect("constant share keys are valid"),
                    SharedDir {
                        host_path: canonical.clone(),
                        read_only: false,
                        conversations,
                    },
                );
                if key == HOST_PROJECTS_KEY {
                    plan.session_files =
                        crate::host_sessions::session_files(&canonical).unwrap_or_default();
                }
                plan.sessions_key = Some(key.to_owned());
            }
            Err(unusable) => plan.unusable = Some(unusable),
        }
    }
    plan
}

/// Whether both folders of the conversation view can be used now, if it is still asked for.
/// What they answer is left for the update of the shares that follows.
pub(crate) async fn is_view_back(inputs: &ShareInputs) -> bool {
    let Some(Sessions {
        folder,
        library: Some(library),
        ..
    }) = sessions_share(inputs)
    else {
        return false;
    };
    let deadline = Instant::now() + VIEW_LIVE_LIMIT;
    let (folder, library) = tokio::join!(folder.is_usable(deadline), library.is_usable(deadline));
    folder && library
}

/// A shared folder as the conversation view knows it: where Linux mounts it and how this
/// computer writes it, from its canonical path. `None` when Linux has no path for it.
pub fn conversation_folder(canonical: &Path) -> Option<cm_conversations::Folder> {
    #[cfg(unix)]
    let guest = canonical.to_owned();
    #[cfg(windows)]
    let guest = crate::guest_path::from_host(canonical)?;
    Some(cm_conversations::Folder::new(
        guest.to_str()?,
        &plain(canonical.to_str()?),
    ))
}

/// What `~/.claude/projects` in Linux is.
struct Sessions {
    key: &'static str,
    /// What is shared under `key`.
    folder: ConversationDir,
    /// The other half of a conversation view.
    library: Option<ConversationDir>,
}

/// The looks at the folder of [`Sessions`] and at its library.
type SessionLooks = (Waiting<PathBuf>, Option<Waiting<PathBuf>>);

impl Sessions {
    /// Has both looked at, side by side.
    fn begin(&self) -> SessionLooks {
        let library = self.library.as_ref().map(ConversationDir::begin);
        (self.folder.begin(), library)
    }

    /// The canonical paths of both, or the first that cannot be used and why.
    async fn usable(
        self,
        (folder, library): SessionLooks,
        deadline: Instant,
    ) -> Result<(PathBuf, Option<PathBuf>), (ConversationDir, Rejection)> {
        let folder = match folder.until(deadline).await {
            Ok(folder) => folder,
            Err(reason) => return Err((self.folder, reason)),
        };
        let (Some(look), Some(dir)) = (library, self.library) else {
            return Ok((folder, None));
        };
        match look.until(deadline).await {
            Ok(library) => Ok((folder, Some(library))),
            Err(reason) => Err((dir, reason)),
        }
    }
}

fn sessions_share(inputs: &ShareInputs) -> Option<Sessions> {
    let paths = &inputs.paths;
    let library = || ConversationDir::Library(paths.mac_conversations.clone());
    let own = ConversationDir::Own;
    let (key, folder, library) = match inputs.sharing {
        SessionSharing::Off => return None,
        SessionSharing::Instances => (POOL_KEY, own(paths.conversations.clone()), None),
        SessionSharing::WithMac => (MAC_SESSIONS_KEY, library(), None),
        SessionSharing::HostProjects(id) => {
            let folder = crate::host_sessions::host_session_directory(paths, id);
            (HOST_PROJECTS_KEY, own(folder), None)
        }
        SessionSharing::Conversations(id) => (
            CONVERSATIONS_KEY,
            own(paths.private_conversations(id)),
            Some(library()),
        ),
    };
    Some(Sessions {
        key,
        folder,
        library,
    })
}

/// A Windows path as Claude Code writes it, without the verbatim prefix canonical paths get.
fn plain(path: &str) -> String {
    if let Some(unc) = path.strip_prefix(r"\\?\UNC\") {
        return format!(r"\\{unc}");
    }
    path.strip_prefix(r"\\?\").unwrap_or(path).to_owned()
}

pub(crate) fn project_key(canonical: &Path, read_only: bool) -> ShareKey {
    let mut hasher = Sha256::new();
    #[cfg(unix)]
    hasher.update(canonical.as_os_str().as_bytes());
    #[cfg(windows)]
    hasher.update(canonical.as_os_str().to_string_lossy().as_bytes());
    hasher.update(if read_only { b"\0ro" } else { b"\0rw" });
    let digest = hasher.finalize();
    let hex: String = digest[..6]
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect();
    ShareKey::new(format!("p-{hex}")).expect("p- and 12 hex digits form a valid share key")
}

pub(crate) fn desired_mounts(
    plan: &SharePlan,
    layout: &GuestShareLayout,
    user: &UserRecord,
) -> DesiredMounts {
    DesiredMounts {
        root: ShareRoot {
            fs_type: layout.fs_type.clone(),
            source: layout.source.clone(),
            path: layout.root.clone(),
        },
        owner: MountOwner {
            uid: user.uid,
            user: user.name.clone(),
            home: user.home.clone(),
        },
        binds: plan.binds.clone(),
        sessions_key: plan
            .sessions_key
            .clone()
            .filter(|key| key != HOST_PROJECTS_KEY),
        session_files: plan.session_files.clone(),
    }
}

#[cfg(all(test, unix))]
mod tests {
    use super::*;
    use crate::spec::FolderIdentity;
    use uuid::Uuid;

    fn inputs(root: &Path, projects: Vec<Project>, sharing: SessionSharing) -> ShareInputs {
        ShareInputs {
            projects,
            sharing,
            paths: DataPaths {
                instances: root.join("instances"),
                conversations: root.join("conversations"),
                mac_conversations: root.join("mac/.claude/projects"),
            },
            rules: FolderRules::new(&[root.join("app-data")]),
            hidden: None,
            guest_home: None,
        }
    }

    async fn plan(inputs: &ShareInputs) -> SharePlan {
        super::plan(inputs, VIEW_LIVE_LIMIT).await
    }

    fn scratch() -> (tempfile::TempDir, PathBuf) {
        let (directory, root) = crate::project_path::tests::scratch_dir("shares-");
        std::fs::create_dir(root.join("app-data")).expect("test app data directory");
        (directory, root)
    }

    fn project(path: &Path, read_only: bool) -> Project {
        Project {
            path: path.to_owned(),
            read_only,
            identity: FolderIdentity::of(path).expect("test project identity"),
        }
    }

    #[test]
    fn project_keys_are_stable_and_depend_on_the_mode() {
        let path = Path::new("/Users/me/app");
        assert_eq!(project_key(path, false), project_key(path, false));
        assert_ne!(project_key(path, false), project_key(path, true));
        let key = project_key(path, false);
        assert!(key.as_str().starts_with("p-"));
        assert_eq!(key.as_str().len(), 14);
    }

    #[test]
    fn removals_are_known_without_touching_any_folder() {
        // None of these folders exist; the wanted keys come from the settings alone.
        let root = Path::new("/Users/nobody-cm-test");
        let gone = Project {
            path: root.join("gone"),
            read_only: false,
            identity: FolderIdentity {
                file_id: 1,
                birth_ns: 0,
            },
        };
        let wanted = wanted_keys(&inputs(root, vec![gone.clone()], SessionSharing::Instances));
        assert_eq!(wanted.len(), 2);
        assert!(wanted.contains(&project_key(&gone.path, false)));
        assert!(wanted.contains(&ShareKey::new("sessions").unwrap()));

        let dir = |path: &str| SharedDir {
            host_path: path.into(),
            read_only: false,
            conversations: None,
        };
        let applied = ShareSet(
            [
                (
                    project_key(&gone.path, false),
                    dir("/Users/nobody-cm-test/gone"),
                ),
                (ShareKey::new("p-000000000000").unwrap(), dir("/x")),
            ]
            .into_iter()
            .collect(),
        );
        let kept = retain(&applied, &wanted);
        assert_eq!(kept.0.len(), 1);
        assert!(kept.0.contains_key(&project_key(&gone.path, false)));
    }

    #[tokio::test]
    async fn skips_folders_that_may_not_be_shared() {
        let (_scratch, root) = scratch();
        let own = root.join("app-data/instances");
        std::fs::create_dir(&own).unwrap();
        let plan = plan(&inputs(
            &root,
            vec![project(&own, false)],
            SessionSharing::Off,
        ))
        .await;
        assert!(plan.set.0.is_empty());
        assert!(matches!(
            plan.skipped.as_slice(),
            [(_, Rejection::Protected)]
        ));
    }

    #[tokio::test]
    async fn skips_folders_that_would_cover_the_linux_home() {
        let (_scratch, root) = scratch();
        let home = root.join("zoe");
        let project_dir = home.join("app");
        std::fs::create_dir_all(&project_dir).unwrap();
        let mut inputs = inputs(
            &root,
            vec![project(&home, false), project(&root, true)],
            SessionSharing::Off,
        );
        inputs.projects.push(project(&project_dir, false));
        inputs.guest_home = Some(home.to_str().unwrap().to_owned());
        let plan = plan(&inputs).await;
        let skipped: Vec<&Path> = plan
            .skipped
            .iter()
            .map(|(path, _)| path.as_path())
            .collect();
        assert_eq!(skipped, [home.as_path(), root.as_path()]);
        assert!(plan.skipped.iter().all(
            |(_, reason)| matches!(reason, Rejection::CoversLinux(path) if Path::new(path) == home)
        ));
        assert_eq!(plan.binds.len(), 1);
        assert_eq!(plan.binds[0].target, project_dir.to_str().unwrap());
    }

    #[tokio::test]
    async fn a_running_linux_goes_without_a_folder_around_one_it_does_not_hide() {
        let (_scratch, root) = scratch();
        let (disk, work) = (root.join("disk"), root.join("work"));
        let own = disk.join("Claude Manager Linux");
        std::fs::create_dir_all(&own).unwrap();
        std::fs::create_dir(&work).unwrap();
        let mut inputs = inputs(
            &root,
            vec![project(&disk, false), project(&work, false)],
            SessionSharing::Off,
        );
        let at_start = inputs.rules.protected().to_vec();
        inputs.rules = inputs.rules.with_protected(&[own]);
        inputs.hidden = Some(at_start);
        let running = plan(&inputs).await;
        let [(path, Rejection::NeedsRestart)] = running.skipped.as_slice() else {
            panic!("{:?}", running.skipped);
        };
        assert_eq!(*path, disk);
        assert!(running.missing.is_empty(), "nothing to look at again");
        assert_eq!(running.binds.len(), 1);
        assert_eq!(running.binds[0].target, work.to_str().unwrap());

        // The next boot takes both, and its Linux keeps them.
        for hidden in [None, Some(inputs.rules.protected().to_vec())] {
            inputs.hidden = hidden;
            let plan = plan(&inputs).await;
            assert!(plan.skipped.is_empty(), "{:?}", plan.skipped);
            assert_eq!(plan.binds.len(), 2);
        }
    }

    #[tokio::test]
    async fn shares_folders_outside_the_old_allowed_places() {
        let directory = tempfile::tempdir().unwrap();
        let temporary = std::fs::canonicalize(directory.path()).unwrap();
        let (_scratch, root) = scratch();
        let plan = plan(&inputs(
            &root,
            vec![project(&temporary, false), project(&root, true)],
            SessionSharing::Off,
        ))
        .await;
        assert!(plan.skipped.is_empty(), "{:?}", plan.skipped);
        assert_eq!(plan.set.0.len(), 2);
    }

    #[tokio::test]
    async fn shares_the_pool_or_the_mac_conversations() {
        let (_scratch, root) = scratch();
        let pool = plan(&inputs(&root, Vec::new(), SessionSharing::Instances)).await;
        assert_eq!(pool.sessions_key.as_deref(), Some("sessions"));
        assert_eq!(
            pool.set.0[&ShareKey::new("sessions").unwrap()].host_path,
            root.join("conversations")
        );
        let mac = plan(&inputs(&root, Vec::new(), SessionSharing::WithMac)).await;
        assert_eq!(mac.sessions_key.as_deref(), Some("sessions-mac"));
        assert!(root.join("mac/.claude/projects").is_dir());
        let off = plan(&inputs(&root, Vec::new(), SessionSharing::Off)).await;
        assert_eq!(off.sessions_key, None);
    }

    #[tokio::test]
    async fn the_conversation_view_takes_its_folders_from_the_shared_ones() {
        let (_scratch, root) = scratch();
        let (app, docs) = (root.join("home/app"), root.join("home/docs"));
        std::fs::create_dir_all(&app).unwrap();
        std::fs::create_dir_all(&docs).unwrap();
        let id = Uuid::from_u128(7);
        let plan = plan(&inputs(
            &root,
            vec![project(&app, false), project(&docs, true)],
            SessionSharing::Conversations(id),
        ))
        .await;
        assert_eq!(plan.sessions_key.as_deref(), Some("conversations"));
        let share = &plan.set.0[&ShareKey::new("conversations").unwrap()];
        assert_eq!(
            share.host_path,
            std::fs::canonicalize(root.join(format!("instances/{id}/conversations"))).unwrap()
        );
        assert!(!share.read_only);
        let view = share.conversations.as_ref().expect("a conversation view");
        assert_eq!(
            view.library,
            std::fs::canonicalize(root.join("mac/.claude/projects")).unwrap()
        );
        assert_eq!(view.account, id.to_string());
        assert_eq!(
            view.origin_log,
            root.join(format!("instances/{id}/conversation-origins.jsonl"))
        );
        let paths: Vec<&str> = view
            .rules
            .folders
            .iter()
            .map(|folder| folder.host_path.as_str())
            .collect();
        let canonical = |path: &Path| {
            std::fs::canonicalize(path)
                .unwrap()
                .to_str()
                .unwrap()
                .to_owned()
        };
        assert_eq!(paths, [canonical(&app), canonical(&docs)]);
        assert_eq!(
            view.rules.folders[0].host_key,
            cm_conversations::project_key(&canonical(&app))
        );
        assert!(
            wanted_keys(&inputs(
                &root,
                Vec::new(),
                SessionSharing::Conversations(id)
            ))
            .contains(&ShareKey::new("conversations").unwrap())
        );
    }

    #[tokio::test]
    async fn a_conversation_folder_that_cannot_be_used_leaves_only_the_view_out() {
        let (_scratch, root) = scratch();
        let app = root.join("app");
        std::fs::create_dir(&app).unwrap();
        let library = root.join("mac/.claude/projects");
        std::fs::create_dir_all(library.parent().unwrap()).unwrap();
        std::fs::write(&library, "").unwrap();
        let inputs = inputs(
            &root,
            vec![project(&app, false)],
            SessionSharing::Conversations(Uuid::from_u128(7)),
        );
        let broken = plan(&inputs).await;
        assert_eq!(broken.set.0.len(), 1);
        assert_eq!(broken.sessions_key, None);
        assert!(broken.skipped.is_empty(), "{:?}", broken.skipped);
        let (dir, reason) = broken.unusable.as_ref().expect("the library is a file");
        assert_eq!(*dir, ConversationDir::Library(library.clone()));
        assert!(matches!(reason, Rejection::Unavailable(_)), "{reason:?}");
        assert_eq!(
            broken.refusals(),
            ["this computer's conversation folder is not shared: the folder cannot be opened"]
        );
        assert!(!is_view_back(&inputs).await);

        std::fs::remove_file(&library).unwrap();
        assert!(is_view_back(&inputs).await);
        let whole = plan(&inputs).await;
        assert_eq!(whole.sessions_key.as_deref(), Some("conversations"));
        assert!(whole.unusable.is_none() && whole.refusals().is_empty());

        let off = ShareInputs {
            sharing: SessionSharing::Off,
            ..inputs
        };
        assert!(!is_view_back(&off).await, "nobody asks for it");
    }

    #[tokio::test]
    async fn read_only_projects_are_read_only_shares_and_binds() {
        let (_scratch, root) = scratch();
        let folder = root.join("docs");
        std::fs::create_dir(&folder).unwrap();
        let plan = plan(&inputs(
            &root,
            vec![project(&folder, true)],
            SessionSharing::Off,
        ))
        .await;
        let key = project_key(&folder, true);
        assert!(plan.set.0[&key].read_only);
        assert_eq!(plan.binds.len(), 1);
        assert!(plan.binds[0].read_only);
        assert_eq!(plan.binds[0].key, key.as_str());
    }

    #[test]
    fn overlaps_are_judged_by_whole_path_components() {
        let shared = vec![
            PathBuf::from("/Users/me/work"),
            PathBuf::from("/Users/me/notes"),
        ];
        let found = |path: &str| overlapping(&shared, Path::new(path)).map(Path::to_owned);
        let work = Some(PathBuf::from("/Users/me/work"));
        assert_eq!(found("/Users/me/work"), work);
        assert_eq!(found("/Users/me/work/app"), work);
        assert_eq!(found("/Users/me"), work);
        assert_eq!(found("/Users/me/work2"), None);
        assert_eq!(found("/Users/me/wor"), None);
        assert_eq!(found("/Users/ann/work"), None);
    }
}
