//! Files a clean-up set aside and did not finish with (`docs/delegation.md`〈建立 worktree〉):
//! Linux stopped or Claude Manager quit between moving a worktree's files aside and removing
//! the worktree, or putting them back failed. Each such folder is named after its worktree
//! (`.cm-task-aside.<worktree>.<random>`). While git still lists that worktree, its files go
//! back before anything works there again (a run of its task, or the next clean-up in the
//! repository); once git no longer lists it, the folder is deleted. Claude Desktop's own
//! folders (`.cm-removing-*`) are never touched here, and its sweep does not know these.

use std::path::{Path, PathBuf};

use super::Team;
use super::git::{Git, NotBack};
use super::naming::WORKTREES;
use super::note::Note;

pub(super) const ASIDE_PREFIX: &str = ".cm-task-aside.";
/// What could not go back: never deleted.
pub(super) const KEPT_PREFIX: &str = ".cm-task-kept.";
/// Folders set aside looked at in one repository at once.
const MAX_ASIDES: usize = 64;

/// A folder beside a worktree that holds, or is to hold, its files.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct Aside {
    /// On this computer.
    pub(super) path: PathBuf,
    /// The worktree it belongs to, on this computer.
    pub(super) worktree: PathBuf,
}

impl Aside {
    /// A new place for `worktree`'s files.
    pub(super) fn new(worktree: &Path) -> Option<Self> {
        let name = worktree.file_name()?.to_str()?;
        Some(Self {
            path: worktree.with_file_name(format!("{ASIDE_PREFIX}{name}.{}", suffix())),
            worktree: worktree.to_owned(),
        })
    }

    /// The folder named `name` in `folder` (a repository's `.claude/worktrees`), if it is one.
    fn of(folder: &Path, name: &str) -> Option<Self> {
        let worktree = worktree_of(name)?;
        Some(Self {
            path: folder.join(name),
            worktree: folder.join(worktree),
        })
    }

    /// The name it takes when not everything goes back.
    pub(super) fn kept(&self) -> PathBuf {
        let name = self
            .path
            .file_name()
            .and_then(|name| name.to_str())
            .and_then(|name| name.strip_prefix(ASIDE_PREFIX))
            .unwrap_or_default();
        self.path.with_file_name(format!("{KEPT_PREFIX}{name}"))
    }
}

/// The worktree folder of a folder set aside: `cm-lucky-t7k2a` of
/// `.cm-task-aside.cm-lucky-t7k2a.0a1b2c3d4e5f`. Worktree names have no dots.
fn worktree_of(name: &str) -> Option<&str> {
    let (worktree, suffix) = name.strip_prefix(ASIDE_PREFIX)?.rsplit_once('.')?;
    let is_plain = |part: &str| {
        !part.is_empty()
            && part
                .bytes()
                .all(|byte| byte.is_ascii_alphanumeric() || byte == b'-')
    };
    (worktree.starts_with("cm-") && is_plain(worktree) && is_plain(suffix)).then_some(worktree)
}

fn suffix() -> String {
    let mut bytes = [0_u8; 6];
    if getrandom::fill(&mut bytes).is_err() {
        let now = jiff::Timestamp::now().as_nanosecond().to_le_bytes();
        bytes.copy_from_slice(&now[..6]);
    }
    bytes.iter().map(|byte| format!("{byte:02x}")).collect()
}

/// The folders set aside in `repository`, read on this computer (no git runs here); only
/// `worktree`'s, when given.
async fn asides_in(repository: &Path, worktree: Option<&Path>) -> Vec<Aside> {
    let folder = repository.join(WORKTREES);
    let wanted = worktree.map(Path::to_owned);
    tokio::task::spawn_blocking(move || {
        let Ok(entries) = std::fs::read_dir(&folder) else {
            return Vec::new();
        };
        entries
            .filter_map(Result::ok)
            .filter(|entry| entry.file_type().is_ok_and(|kind| kind.is_dir()))
            .filter_map(|entry| Aside::of(&folder, entry.file_name().to_str()?))
            .filter(|aside| {
                wanted
                    .as_ref()
                    .is_none_or(|wanted| aside.worktree == *wanted)
            })
            .take(MAX_ASIDES)
            .collect()
    })
    .await
    .unwrap_or_default()
}

fn guest(path: &Path) -> Option<String> {
    cm_instance::guest_path(path)
}

impl Team {
    /// Puts back what clean-ups left aside for `worktree` before anything works there; the
    /// note to fail with when its files are not all back.
    pub(super) async fn recover_worktree(
        &self,
        git: &Git<'_>,
        repository: &Path,
        worktree: &Path,
    ) -> Result<(), Note> {
        if asides_in(repository, Some(worktree)).await.is_empty() {
            return Ok(());
        }
        let _turn = self.worktrees.cleanup(repository).await;
        let unrecovered = self.recover_asides(git, repository, Some(worktree)).await;
        unrecovered
            .into_iter()
            .find(|(aside, _)| aside.worktree == worktree)
            .map_or(Ok(()), |(_, note)| Err(note))
    }

    /// With the repository's clean-up turn held: puts back the files of every folder set
    /// aside whose worktree git still lists (only `worktree`'s, when given), and deletes the
    /// folders whose worktree it no longer lists. A task whose files are not all back says
    /// where they are; those notes are returned.
    pub(super) async fn recover_asides(
        &self,
        git: &Git<'_>,
        repository: &Path,
        worktree: Option<&Path>,
    ) -> Vec<(Aside, Note)> {
        let asides = asides_in(repository, worktree).await;
        if asides.is_empty() {
            return Vec::new();
        }
        let listed = match git.worktree_paths(repository).await {
            Ok(listed) => listed,
            Err(problem) => {
                tracing::warn!(%problem, "could not ask git which worktrees files set aside belong to");
                return Vec::new();
            }
        };
        let mut unrecovered = Vec::new();
        for aside in asides {
            let (Some(place), Some(home)) = (guest(&aside.path), guest(&aside.worktree)) else {
                continue;
            };
            if !listed.contains(&home) {
                tracing::info!("deleting files set aside for a worktree git no longer lists");
                git.clear_away(repository, &place).await;
                continue;
            }
            let kept = aside.kept();
            let Some(kept_place) = guest(&kept) else {
                continue;
            };
            let back = git.put_back(repository, &place, &home, &kept_place).await;
            tracing::info!(
                is_back = back.is_ok(),
                "files a clean-up set aside were put back in their worktree"
            );
            if let Err(why) = back {
                let note = self.not_back(&aside, &why).await;
                unrecovered.push((aside, note));
            }
        }
        unrecovered
    }

    /// Notes on the task whose worktree `aside` belongs to that its files are not all back.
    pub(super) async fn not_back(&self, aside: &Aside, why: &NotBack) -> Note {
        let (folder, is_kept) = match why {
            NotBack::Kept => (aside.kept(), true),
            NotBack::Unran(_) => (aside.path.clone(), false),
        };
        if let NotBack::Unran(problem) = why {
            tracing::warn!(%problem, "files set aside could not be put back yet");
        }
        let note = Note::FilesSetAside {
            folder: folder.display().to_string(),
            is_kept,
        };
        // By path, not text: Windows takes either slash.
        let task = self
            .board()
            .entries()
            .find(|entry| Path::new(&entry.job.worktree) == aside.worktree)
            .map(|entry| entry.job.id.clone());
        if let Some(id) = task {
            let saved = note.clone();
            self.change(&id, true, |entry| entry.note = Some(saved))
                .await;
        }
        note
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_folder_set_aside_names_its_worktree() {
        let worktree = Path::new("/r/.claude/worktrees/cm-lucky-t7k2a-2");
        let aside = Aside::new(worktree).unwrap();
        let name = aside.path.file_name().unwrap().to_str().unwrap().to_owned();
        assert!(
            name.starts_with(".cm-task-aside.cm-lucky-t7k2a-2."),
            "{name}"
        );
        let folder = Path::new("/r/.claude/worktrees");
        assert_eq!(Aside::of(folder, &name), Some(aside.clone()));
        assert!(
            aside
                .kept()
                .to_str()
                .unwrap()
                .starts_with("/r/.claude/worktrees/.cm-task-kept.cm-lucky-t7k2a-2.")
        );
        for other in [
            ".cm-removing-0a1b2c",
            ".cm-task-aside.cm-lucky",
            ".cm-task-aside..0a1b",
            ".cm-task-aside.other-t1.0a1b",
            ".cm-task-aside.cm-a/b.0a1b",
            ".cm-task-kept.cm-lucky-t1.0a1b",
            "cm-lucky-t1",
        ] {
            assert_eq!(Aside::of(folder, other), None, "{other}");
        }
    }
}
