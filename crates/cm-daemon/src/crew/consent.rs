//! Where the person let an account's Antigravity work for a project. `agy` asks nobody before it
//! runs the hooks and MCP servers that somebody wrote into a folder, and whoever opens a folder
//! with it has to say that they may (`provider_folder_not_trusted`). Nobody watches a member or a
//! 駕駛員, so the App's window says so where one of them is chosen, and the press that puts it on
//! a card is the answer. Only that press is: not a phone's, a plugin's or a 駕駛員's, nor a card
//! that was there without it. It is about the folders the project had then: one that comes later
//! is asked about by itself.
//!
//! Kept in `<data>/crew-consents.json`, never in a backup, and forgotten with the card or folder.

use std::collections::{BTreeMap, BTreeSet};
use std::future::Future;
use std::io;
use std::path::{Path, PathBuf};
use std::sync::{Mutex, MutexGuard, PoisonError};

use cm_model::InstanceId;
use cm_proto::{ApiError, CrewProject, NewCrewMember, TeamMemberRef};
use serde::{Deserialize, Serialize};

use super::Crew;
use super::asker::{Asker, asker, is_in_window};
use super::directory::Project;
use crate::plugins::install::write_atomically;
use crate::teams::validate::plain;

const FILE: &str = "crew-consents.json";
/// Below a repository, where the worktrees of its tasks and goals are.
const WORKTREES: &str = ".claude/worktrees";

/// Where each account's Antigravity may work, as the project has its folders.
type Folders = BTreeMap<InstanceId, BTreeSet<String>>;
/// The same of each project.
type Kept = BTreeMap<String, Folders>;

#[derive(Debug, Default, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
struct File {
    antigravity: Kept,
}

pub(super) struct Consents {
    path: PathBuf,
    /// The person's home folder, as it is called and as it resolves.
    homes: [PathBuf; 2],
    kept: Mutex<Kept>,
    /// Held while the file is written, so that the last one written is the latest.
    writing: tokio::sync::Mutex<()>,
}

impl Consents {
    /// `data`: the daemon's data folder. A file that cannot be read lets nobody work anywhere.
    pub(super) fn new(data: &Path, home: &Path) -> Self {
        let path = data.join(FILE);
        let resolved = home.canonicalize().unwrap_or_else(|_| home.to_owned());
        Self {
            kept: Mutex::new(read(&path)),
            path,
            homes: [plain(home), plain(&resolved)],
            writing: tokio::sync::Mutex::default(),
        }
    }

    fn kept(&self) -> MutexGuard<'_, Kept> {
        self.kept.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// The folders of `project` the person said `account`'s may work in.
    fn folders(&self, project: &str, account: InstanceId) -> BTreeSet<String> {
        let kept = self.kept();
        let folders = kept.get(project).and_then(|found| found.get(&account));
        folders.cloned().unwrap_or_default()
    }

    /// Lets each of `accounts` work in `folders`; what is new of that.
    async fn give(
        &self,
        project: &str,
        accounts: BTreeSet<InstanceId>,
        folders: &[String],
    ) -> Folders {
        let new = {
            let mut kept = self.kept();
            let mut new = Folders::new();
            for account in accounts {
                let its = kept.entry(project.to_owned()).or_default();
                let known = its.entry(account).or_default();
                let added = folders
                    .iter()
                    .filter(|folder| known.insert((*folder).clone()));
                let added: BTreeSet<String> = added.cloned().collect();
                if !added.is_empty() {
                    new.insert(account, added);
                }
            }
            drop_empty(&mut kept);
            new
        };
        if !new.is_empty() {
            self.write().await;
        }
        new
    }

    /// Forgets each folder of an account that `is_gone` says.
    async fn forget(&self, is_gone: impl Fn(&str, InstanceId, &str) -> bool + Send) {
        let is_changed = {
            let mut kept = self.kept();
            let count = |kept: &Kept| -> usize {
                let folders = kept.values().flat_map(BTreeMap::values);
                folders.map(BTreeSet::len).sum()
            };
            let before = count(&kept);
            for (project, accounts) in kept.iter_mut() {
                for (account, folders) in accounts.iter_mut() {
                    folders.retain(|folder| !is_gone(project, *account, folder));
                }
            }
            drop_empty(&mut kept);
            count(&kept) != before
        };
        if is_changed {
            self.write().await;
        }
    }

    /// One that cannot be written holds until the daemon ends.
    async fn write(&self) {
        let _writing = self.writing.lock().await;
        let file = File {
            antigravity: self.kept().clone(),
        };
        let path = self.path.clone();
        let written = tokio::task::spawn_blocking(move || {
            let bytes = serde_json::to_vec(&file).map_err(io::Error::other)?;
            write_atomically(&path, &bytes)
        });
        match written.await {
            Ok(Ok(())) => {}
            Ok(Err(error)) => {
                tracing::warn!(kind = ?error.kind(), "could not keep where Antigravity may work");
            }
            Err(_) => tracing::warn!("could not keep where Antigravity may work"),
        }
    }

    fn is_home_in(&self, folder: &Path) -> bool {
        // The same folder by another spelling is one on most computers.
        let lower = |path: &Path| PathBuf::from(path.to_string_lossy().to_lowercase());
        let folder = lower(folder);
        self.homes
            .iter()
            .any(|home| lower(home).starts_with(&folder))
    }
}

fn drop_empty(kept: &mut Kept) {
    for accounts in kept.values_mut() {
        accounts.retain(|_, folders| !folders.is_empty());
    }
    kept.retain(|_, accounts| !accounts.is_empty());
}

fn read(path: &Path) -> Kept {
    match std::fs::read(path) {
        Ok(bytes) => match serde_json::from_slice::<File>(&bytes) {
            Ok(file) => file.antigravity,
            Err(_) => {
                tracing::warn!("what was kept of where Antigravity may work could not be read");
                Kept::default()
            }
        },
        Err(error) => {
            if error.kind() != io::ErrorKind::NotFound {
                tracing::warn!(kind = ?error.kind(), "could not read where Antigravity may work");
            }
            Kept::default()
        }
    }
}

/// The folder that is trusted with `folder`: the repository, for a worktree the crew made in it.
fn trusted_with(folder: &Path) -> &Path {
    folder
        .ancestors()
        .skip(1)
        .filter(|above| above.ends_with(WORKTREES))
        .last()
        .and_then(|made_in| made_in.parent()?.parent())
        .unwrap_or(folder)
}

/// Whether `folder` is of a project of `folders`: one of them or below it, or a worktree of a
/// repository they are in.
fn is_projects(folder: &Path, folders: &[String]) -> bool {
    let root = trusted_with(folder);
    let is_worktree = root != folder;
    folders.iter().map(Path::new).any(|own| {
        let is_below = root.starts_with(own);
        is_below || (is_worktree && own.starts_with(root))
    })
}

/// The accounts whose Antigravity has a card among `workers`.
fn accounts_of<'a>(workers: impl IntoIterator<Item = &'a TeamMemberRef>) -> BTreeSet<InstanceId> {
    workers.into_iter().filter_map(antigravity_of).collect()
}

fn antigravity_of(worker: &TeamMemberRef) -> Option<InstanceId> {
    match worker {
        TeamMemberRef::Antigravity(account) => Some(*account),
        TeamMemberRef::Account(_)
        | TeamMemberRef::Codex(_)
        | TeamMemberRef::Agent(_)
        | TeamMemberRef::Unknown => None,
    }
}

fn has_card(projects: &[Project], id: &str, account: InstanceId) -> bool {
    let worker = TeamMemberRef::Antigravity(account);
    projects
        .iter()
        .filter(|project| project.view.id == id)
        .any(|project| {
            let mut members = project.view.members.iter();
            members.any(|member| member.worker == worker)
        })
}

fn has_folder(projects: &[Project], id: &str, folder: &str) -> bool {
    projects
        .iter()
        .filter(|project| project.view.id == id)
        .any(|project| project.view.folders.iter().any(|found| found == folder))
}

impl Crew {
    /// Does `change`, which puts `workers` on cards of `project`: asked for in the App's window,
    /// the person let them work in its folders, if it is the person and comes to pass. Known
    /// before the change, as what waited for such a card starts with it.
    pub(super) async fn as_let<'a, T>(
        &self,
        project: &str,
        workers: impl IntoIterator<Item = &'a TeamMemberRef>,
        change: impl Future<Output = Result<T, ApiError>>,
    ) -> Result<T, ApiError> {
        let accounts = match asker()? {
            Asker::Person if is_in_window() => accounts_of(workers),
            Asker::Person | Asker::Plugin(_) => BTreeSet::new(),
        };
        if accounts.is_empty() {
            return change.await;
        }
        let folders = self.folders_of(project);
        let new = self.consents.give(project, accounts, &folders).await;
        let done = change.await;
        if done.is_err() {
            let is_back = |of: &str, account: InstanceId, folder: &str| {
                let given = new.get(&account).filter(|_| of == project);
                given.is_some_and(|folders| folders.contains(folder))
            };
            self.consents.forget(is_back).await;
        }
        done
    }

    /// The person was `told_of` folders in the App's window as they picked them: whoever has a
    /// card of `project` may work in those it has now and had not `before`, and in no others for
    /// that.
    pub(super) async fn let_into_new(
        &self,
        project: &CrewProject,
        before: &[String],
        told_of: Vec<String>,
    ) {
        if !is_in_window() {
            return;
        }
        // By the names the project has them.
        let Ok(mut added) = self.checked_folders(told_of).await else {
            return;
        };
        added.retain(|folder| project.folders.contains(folder) && !before.contains(folder));
        if !added.is_empty() {
            let accounts = accounts_of(project.members.iter().map(|member| &member.worker));
            self.consents.give(&project.id, accounts, &added).await;
        }
    }

    /// The worker that saving `member` as the card `id` gives it anew.
    pub(super) fn new_on_card<'a>(
        &self,
        project: &str,
        id: &str,
        member: &'a NewCrewMember,
    ) -> Option<&'a TeamMemberRef> {
        let before = self.project(project).ok();
        let before = before.as_ref().and_then(|project| project.member(id));
        let is_same = before.is_some_and(|before| before.worker == member.worker);
        (!is_same).then_some(&member.worker)
    }

    /// The projects were `before` and are as the state has them now.
    pub(super) async fn follow_consents(&self, before: &[Project]) {
        let now = self.state().projects.clone();
        let is_gone = |project: &str, account: InstanceId, folder: &str| {
            let had_card = has_card(before, project, account);
            let had_folder = has_folder(before, project, folder);
            (had_card && !has_card(&now, project, account))
                || (had_folder && !has_folder(&now, project, folder))
        };
        self.consents.forget(is_gone).await;
    }

    /// The first look at the projects: whatever went while nobody looked is forgotten.
    pub(super) async fn take_up_consents(&self) {
        let now = self.state().projects.clone();
        let is_gone = |project: &str, account: InstanceId, folder: &str| {
            !has_card(&now, project, account) || !has_folder(&now, project, folder)
        };
        self.consents.forget(is_gone).await;
    }

    /// Whether `worker`'s program is told that it may work in `folder`, where a conversation for
    /// `project` is about to begin: only for those of the project's own that the person was told
    /// of, and never for what holds the home folder, which is the person's to say.
    pub(super) fn lets_work(&self, project: &str, worker: &TeamMemberRef, folder: &Path) -> bool {
        let Some(account) = antigravity_of(worker) else {
            return false;
        };
        let told_of = self.consents.folders(project, account);
        let mut own = self.folders_of(project);
        own.retain(|folder| told_of.contains(folder));
        let is_let = is_projects(folder, &own) && !self.consents.is_home_in(trusted_with(folder));
        if is_let {
            tracing::info!(project, instance = %account, "an account's Antigravity may work in this project's folder, as the person said when adding it");
        }
        is_let
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn folders(folders: &[&str]) -> Vec<String> {
        folders.iter().map(|&folder| folder.to_owned()).collect()
    }

    #[test]
    fn a_worktree_is_trusted_with_its_repository() {
        for (folder, with) in [
            ("/work/app", "/work/app"),
            ("/work/app/.claude/worktrees/cm-a-t1", "/work/app"),
            ("/work/app/.claude/worktrees/cm-a-t1/web", "/work/app"),
            (
                "/work/app/.claude/worktrees/one/.claude/worktrees/two",
                "/work/app",
            ),
            ("/work/app/.claude/worktrees", "/work/app/.claude/worktrees"),
        ] {
            assert_eq!(trusted_with(Path::new(folder)), Path::new(with), "{folder}");
        }
    }

    #[test]
    fn only_the_projects_own_folders_and_worktrees_are_its() {
        let own = folders(&["/work/app", "/mono/web"]);
        for folder in [
            "/work/app",
            "/work/app/docs",
            "/work/app/.claude/worktrees/cm-a-t1",
            // The repository its folder is in, as a worktree of it has all of that.
            "/mono/.claude/worktrees/cm-a-t1",
        ] {
            assert!(is_projects(Path::new(folder), &own), "{folder}");
        }
        for folder in [
            "/work",
            "/work/application",
            "/work/other",
            "/work/other/.claude/worktrees/cm-a-t1",
            "/mono",
            "/mono/api",
        ] {
            assert!(!is_projects(Path::new(folder), &own), "{folder}");
        }
    }

    #[test]
    fn whatever_holds_the_home_folder_is_never_answered_for() {
        let data = tempfile::tempdir().unwrap();
        let consents = Consents::new(data.path(), Path::new("/Users/me"));
        for folder in ["/", "/Users", "/Users/me", "/users/ME"] {
            assert!(consents.is_home_in(Path::new(folder)), "{folder}");
        }
        for folder in ["/Users/me/app", "/Users/mel", "/work"] {
            assert!(!consents.is_home_in(Path::new(folder)), "{folder}");
        }
    }

    #[cfg(unix)]
    #[test]
    fn a_home_folder_that_is_a_link_is_known_by_both_its_names() {
        let data = tempfile::tempdir().unwrap();
        let root = data.path().canonicalize().unwrap();
        std::fs::create_dir(root.join("real")).unwrap();
        std::os::unix::fs::symlink(root.join("real"), root.join("home")).unwrap();
        let consents = Consents::new(&root, &root.join("home"));
        assert!(consents.is_home_in(&root.join("real")));
        assert!(consents.is_home_in(&root.join("home")));
    }

    #[tokio::test]
    async fn what_the_person_said_is_there_after_a_restart_and_a_broken_file_says_nothing() {
        let data = tempfile::tempdir().unwrap();
        let account = InstanceId::generate();
        let new = || Consents::new(data.path(), Path::new("/Users/me"));
        let set = |folders: &[&str]| -> BTreeSet<String> {
            folders.iter().map(|&folder| folder.to_owned()).collect()
        };
        let one = || BTreeSet::from([account]);
        let first = new();
        assert_eq!(first.folders("gabc12", account), set(&[]));
        let given = first.give("gabc12", one(), &folders(&["/work/app"])).await;
        assert_eq!(given, BTreeMap::from([(account, set(&["/work/app"]))]));
        let both = folders(&["/work/app", "/work/site"]);
        let given = first.give("gabc12", one(), &both).await;
        let added = BTreeMap::from([(account, set(&["/work/site"]))]);
        assert_eq!(given, added, "the other was there already");
        let there = set(&["/work/app", "/work/site"]);
        assert_eq!(new().folders("gabc12", account), there);
        assert_eq!(new().folders("gother", account), set(&[]));
        first.forget(|_, _, folder| folder == "/work/app").await;
        assert_eq!(new().folders("gabc12", account), set(&["/work/site"]));
        std::fs::write(data.path().join(FILE), b"{\"antigravity\":7}").unwrap();
        assert_eq!(new().folders("gabc12", account), set(&[]));
    }
}
