//! Which Mac folders the VM sees, and where Linux mounts them.
//!
//! Keys: `p-<12 hex>` per project (hash of path and read-only flag, so a
//! change produces a new key and a fresh bind instead of a stale one),
//! `sessions` for the shared conversation pool, `sessions-mac` for the Mac's
//! own conversations. Keys come from the daemon's canonical paths alone, so
//! what to withdraw is known without touching any folder.

use std::collections::BTreeSet;
#[cfg(unix)]
use std::fs::DirBuilder;
#[cfg(unix)]
use std::os::unix::ffi::OsStrExt;
#[cfg(unix)]
use std::os::unix::fs::DirBuilderExt;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use cm_guest::mounts::{BindMount, DesiredMounts, MountOwner, ShareRoot};
use cm_vm::{GuestShareLayout, ShareKey, ShareSet, SharedDir};
use sha2::{Digest, Sha256};

use crate::error::{InstanceError, Result};
use crate::folder_checks::{FOLDER_CHECK_TIMEOUT, check_each};
use crate::folder_rules::FolderRules;
use crate::project_path::{self, Rejection};
use crate::spec::{DataPaths, Project, SessionSharing};
use crate::store::UserRecord;

const POOL_KEY: &str = "sessions";
const MAC_SESSIONS_KEY: &str = "sessions-mac";
const HOST_PROJECTS_KEY: &str = "sessions-projects";
const CONVERSATIONS_KEY: &str = "conversations";

/// Everything one apply needs, captured at one moment.
#[derive(Debug, Clone)]
pub(crate) struct ShareInputs {
    pub projects: Vec<Project>,
    pub sharing: SessionSharing,
    pub paths: DataPaths,
    pub rules: FolderRules,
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
    /// Folders left out (gone, replaced, no longer allowed) with the reason.
    pub skipped: Vec<(PathBuf, Rejection)>,
    /// The projects of `skipped` whose folder failed its check, and may pass it later.
    pub missing: Vec<Project>,
}

impl SharePlan {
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
    if let Some((key, _)) = sessions_share(inputs) {
        keys.insert(ShareKey::new(key).expect("constant share keys are valid"));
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
/// outer one would leave the inner one reachable. Each folder gets
/// [`FOLDER_CHECK_TIMEOUT`].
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
    let rules = Arc::new(rules.clone());
    let checked = check_each(projects.to_vec(), FOLDER_CHECK_TIMEOUT, move |project| {
        project_path::verify_project(&project, &rules)
    })
    .await;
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

/// Checks every folder (each within [`FOLDER_CHECK_TIMEOUT`]) and creates the
/// conversation folder if needed.
pub(crate) async fn plan(inputs: &ShareInputs) -> SharePlan {
    let rules = Arc::new(inputs.rules.clone());
    let checked = check_each(
        inputs.projects.clone(),
        FOLDER_CHECK_TIMEOUT,
        move |project| project_path::verify_project(&project, &rules),
    )
    .await;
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
    if let Some((key, folder)) = sessions_share(inputs) {
        let library = (key == CONVERSATIONS_KEY).then(|| inputs.paths.mac_conversations.clone());
        let checked = check_each(
            vec![(folder.clone(), library)],
            FOLDER_CHECK_TIMEOUT,
            |(folder, library)| {
                let own = conversation_dir(&folder)?;
                let library = library
                    .map(|library| conversation_dir(&library))
                    .transpose()?;
                Ok((own, library))
            },
        )
        .await;
        match checked.into_iter().next() {
            Some(Ok((canonical, library))) => {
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
            Some(Err(reason)) => plan.skipped.push((folder.to_owned(), reason)),
            None => {}
        }
    }
    plan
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

fn sessions_share(inputs: &ShareInputs) -> Option<(&'static str, PathBuf)> {
    match inputs.sharing {
        SessionSharing::Off => None,
        SessionSharing::Instances => Some((POOL_KEY, inputs.paths.conversations.clone())),
        SessionSharing::WithMac => Some((MAC_SESSIONS_KEY, inputs.paths.mac_conversations.clone())),
        SessionSharing::HostProjects(id) => Some((
            HOST_PROJECTS_KEY,
            crate::host_sessions::host_session_directory(&inputs.paths, id),
        )),
        SessionSharing::Conversations(id) => {
            Some((CONVERSATIONS_KEY, inputs.paths.private_conversations(id)))
        }
    }
}

/// A Windows path as Claude Code writes it, without the verbatim prefix canonical paths get.
fn plain(path: &str) -> String {
    if let Some(unc) = path.strip_prefix(r"\\?\UNC\") {
        return format!(r"\\{unc}");
    }
    path.strip_prefix(r"\\?\").unwrap_or(path).to_owned()
}

/// Conversation folders come from the daemon, not the user, so only the
/// basic checks apply; they are created on first use.
fn conversation_dir(folder: &Path) -> std::result::Result<PathBuf, Rejection> {
    #[cfg(unix)]
    DirBuilder::new()
        .recursive(true)
        .mode(0o700)
        .create(folder)
        .map_err(Rejection::Unavailable)?;
    #[cfg(windows)]
    cm_platform::create_private_dir(folder)
        .map_err(|error| Rejection::Unavailable(std::io::Error::other(error)))?;
    project_path::canonical_dir(folder)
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
            guest_home: None,
        }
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
