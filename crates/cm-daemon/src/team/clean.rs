//! `team.clean`: removes a task's worktree, and its branch when asked, with git in the main
//! account's Linux (or a helper account's when only it runs; an agent's worktree is always
//! the main account's). Nothing outside the worktree Claude Manager made is ever touched.
//! Through the shared folder git deletes a file per round trip, minutes for a big worktree,
//! while a rename is one: its files are first moved aside beside it, git removes the worktree
//! with only its `.git` left (so git's own list stays right), and a process of its own in that
//! Linux deletes what was set aside. One clean-up at a time per repository; each first puts
//! back what an earlier one left aside (`leftovers.rs`). While it runs, nothing starts the
//! task (`Entry::is_cleaning`).

use std::path::{Path, PathBuf};

use cm_proto::{TeamJob, TeamWorkLoss};

use super::Team;
use super::board::{self, Entry};
use super::git::{Git, failed};
use super::jobs::Refusal;
use super::leftovers::Aside;
use super::{folders, limits, naming};

/// Why a task cannot go on or run while it is cleaned up.
pub(super) const CLEANING: &str = "the task's worktree is being cleaned up; wait until that ends, then hand the task out again if it is still needed";

/// Marks a task as being cleaned up while it lives.
struct Cleaning<'a> {
    team: &'a Team,
    id: String,
}

impl Drop for Cleaning<'_> {
    fn drop(&mut self) {
        if let Some(entry) = self.team.board().get_mut(&self.id) {
            entry.is_cleaning = false;
        }
    }
}

/// What a clean-up works on, checked against what Claude Manager created.
struct Target {
    repository: PathBuf,
    worktree: PathBuf,
    /// The worktree as Linux sees it.
    guest: String,
    branch: String,
}

/// Why a clean-up did not happen.
pub(super) enum Unclean {
    Refused(Refusal),
    /// It would drop uncommitted changes or unmerged commits: only with `force`.
    NeedsForce(TeamWorkLoss, String),
}

impl From<Refusal> for Unclean {
    fn from(refusal: Refusal) -> Self {
        Self::Refused(refusal)
    }
}

impl Team {
    pub(super) async fn clean(
        &self,
        id: &str,
        delete_branch: bool,
        force: bool,
    ) -> Result<TeamJob, Refusal> {
        self.clean_checked(id, delete_branch, force)
            .await
            .map_err(|unclean| match unclean {
                Unclean::Refused(refusal) => refusal,
                Unclean::NeedsForce(_, reason) => Refusal::NotNow(reason),
            })
    }

    pub(super) async fn clean_checked(
        &self,
        id: &str,
        delete_branch: bool,
        force: bool,
    ) -> Result<TeamJob, Unclean> {
        let (leader, helper, target, is_cleaned) = {
            let mut board = self.board();
            let entry = board.get_mut(id).ok_or(Refusal::Unknown)?;
            if board::is_active(entry.job.state) {
                return Err(not_now(
                    "the task is still running; pause or cancel it before cleaning up",
                )
                .into());
            }
            if entry.is_cleaning {
                return Err(not_now("the task's worktree is being cleaned up already").into());
            }
            entry.is_cleaning = true;
            (
                entry.job.leader,
                entry.job.helper,
                target(entry),
                entry.job.cleaned,
            )
        };
        let _cleaning = Cleaning {
            team: self,
            id: id.to_owned(),
        };
        let target = target?;
        if is_cleaned && !delete_branch {
            return self.job(id).ok_or(Unclean::Refused(Refusal::Unknown));
        }
        // Neither account is started just to clean up.
        let account = std::iter::once(leader)
            .chain(helper)
            .find(|account| self.linux.running_since(*account).is_some())
            .ok_or_else(|| match helper {
                Some(_) => not_now(
                    "start the main account or the helper first: git runs in their sandboxes",
                ),
                None => not_now("start the main account first: git runs in its sandbox"),
            })?;
        let folders = self
            .store
            .call(|store| store.list_folders())
            .await
            .map_err(|_| not_now("Claude Manager could not read its shared folders"))?;
        if folders::shared_folder(&target.repository, &folders, account).is_none() {
            return Err(not_now(
                "the task's repository is no longer in a folder shared with that account",
            )
            .into());
        }
        let git = Git {
            linux: self.linux.as_ref(),
            account,
            origin: format!("team:{id}"),
        };
        let repository = target.repository.as_path();
        let _turn = self.worktrees.cleanup(repository).await;
        // An earlier clean-up stopped part way: its files go back first, or go.
        self.recover_asides(&git, repository, None).await;
        let listed = git
            .run(repository, &["worktree", "list", "--porcelain"])
            .await
            .map_err(Refusal::NotNow)?;
        let line = format!("worktree {}", target.guest);
        let is_listed = listed.code == Some(0) && listed.stdout.lines().any(|found| found == line);
        // Line-ending-only differences (CRLF from git on Windows) are not changes to keep,
        // but git refuses to remove such a worktree without `--force`.
        let mut is_dirty_to_git = false;
        // Forced, whatever is left goes: nothing to look at first.
        if is_listed && !force {
            let left = git
                .uncommitted(&target.worktree)
                .await
                .map_err(Refusal::NotNow)?;
            is_dirty_to_git = left.is_dirty_to_git;
            if !left.lines.is_empty() {
                return Err(Unclean::NeedsForce(
                    TeamWorkLoss::Uncommitted,
                    "the worktree has changes that are not committed; clean up with force to drop them"
                        .into(),
                ));
            }
        }
        let head = format!("refs/heads/{}", target.branch);
        let has_branch = delete_branch
            && git
                .run(repository, &["rev-parse", "--verify", "--quiet", &head])
                .await
                .map_err(Refusal::NotNow)?
                .code
                == Some(0);
        if has_branch && !force {
            let merged = git
                .run(
                    repository,
                    &["merge-base", "--is-ancestor", &target.branch, "HEAD"],
                )
                .await
                .map_err(Refusal::NotNow)?;
            if merged.code != Some(0) {
                return Err(Unclean::NeedsForce(
                    TeamWorkLoss::Unmerged,
                    format!(
                        "{} is not merged into the main account's current branch; delete it with force to drop its commits",
                        target.branch
                    ),
                ));
            }
        }
        if is_listed {
            // Images sent with messages; git would also take them with the worktree.
            let worktree = target.worktree.clone();
            let _ = tokio::task::spawn_blocking(move || {
                super::live::attach::remove(&worktree);
            })
            .await;
            self.remove_worktree(&git, &target, force, is_dirty_to_git)
                .await?;
        }
        if has_branch {
            let deleted = git
                .run(repository, &["branch", "-D", &target.branch])
                .await
                .map_err(Refusal::NotNow)?;
            if deleted.code != Some(0) {
                return Err(Refusal::NotNow(failed("git branch -D", &deleted)).into());
            }
        }
        tracing::info!(job = id, deleted_branch = has_branch, "cleaned up a task");
        self.change(id, true, |entry| entry.job.cleaned = true)
            .await
            .ok_or(Unclean::Refused(Refusal::Unknown))
    }
}

impl Team {
    /// Sets the worktree's files aside, and unless forced checks once more that nothing would
    /// be lost: the files set aside, and what is still in the worktree (what would not move,
    /// or was written since). Then git removes what is left and the files are deleted in the
    /// background. A removal that does not happen puts every file back; one whose files do
    /// not all go back says where they are on the task.
    async fn remove_worktree(
        &self,
        git: &Git<'_>,
        target: &Target,
        force: bool,
        is_dirty_to_git: bool,
    ) -> Result<(), Unclean> {
        let repository = target.repository.as_path();
        let aside = Aside::new(&target.worktree)
            .ok_or_else(|| not_now("the worktree's path is not valid"))?;
        let (place, kept) = (guest(&aside.path), guest(&aside.kept()));
        let (Some(place), Some(kept)) = (place, kept) else {
            return Err(not_now("the worktree's path is not valid").into());
        };
        // Git keeps a clean worktree's submodules unless forced: it is left to say so.
        let modules = target.worktree.join(".gitmodules");
        let has_submodules = tokio::fs::symlink_metadata(&modules).await.is_ok();
        let is_aside =
            (force || !has_submodules) && git.set_aside(repository, &target.guest, &place).await;
        if is_aside
            && !force
            && let Err(unclean) = self.second_look(git, target, &place).await
        {
            self.put_back(git, target, &aside, &place, &kept).await;
            return Err(unclean);
        }
        let mut remove = vec!["worktree", "remove"];
        // Its files are gone to git once set aside; they were checked.
        if is_aside || force || is_dirty_to_git {
            remove.push("--force");
        }
        remove.push(&target.guest);
        let removed = git
            .run_within(repository, &remove, super::worktrees::WORKTREE_LIMIT)
            .await;
        let problem = match removed {
            Ok(removed) if removed.code == Some(0) => None,
            Ok(removed) => Some(failed("git worktree remove", &removed)),
            Err(problem) => Some(problem),
        };
        if let Some(problem) = problem {
            if is_aside {
                self.put_back(git, target, &aside, &place, &kept).await;
            }
            return Err(Refusal::NotNow(problem).into());
        }
        if is_aside {
            git.clear_away(repository, &place).await;
        }
        Ok(())
    }

    /// Nothing set aside, and nothing left in the worktree but its `.git`, holds work.
    async fn second_look(
        &self,
        git: &Git<'_>,
        target: &Target,
        place: &str,
    ) -> Result<(), Unclean> {
        let loses = || {
            Unclean::NeedsForce(
                TeamWorkLoss::Uncommitted,
                "the worktree has changes that are not committed; clean up with force to drop them"
                    .into(),
            )
        };
        let left = git
            .uncommitted_in(&target.worktree, Some(place))
            .await
            .map_err(|problem| Unclean::Refused(Refusal::NotNow(problem)))?;
        if !left.lines.is_empty() {
            return Err(loses());
        }
        let still = git
            .left_in(&target.repository, &target.guest)
            .await
            .map_err(|problem| Unclean::Refused(Refusal::NotNow(problem)))?;
        if !still.is_empty() {
            tracing::info!(left = still.len(), "files stayed in a worktree set aside");
            return Err(loses());
        }
        Ok(())
    }

    async fn put_back(
        &self,
        git: &Git<'_>,
        target: &Target,
        aside: &Aside,
        place: &str,
        kept: &str,
    ) {
        if let Err(why) = git
            .put_back(&target.repository, place, &target.guest, kept)
            .await
        {
            self.not_back(aside, &why).await;
        }
    }
}

impl Team {
    /// Removes a worktree a goal's checks run in (`docs/team-dispatch.md`〈檢查用的
    /// worktree〉: `cm-goal-<goal>`, or `cm-goal-<goal>-host` for this computer's cells of its
    /// acceptance matrix), the quick way: its files set aside, git forgets it, and a process of
    /// its own in that Linux deletes them. It holds nothing but a checkout and build output only
    /// Claude Manager made, so nothing is checked first or put back. Only `worktree` (as Claude
    /// Manager names it, under `repository`) is ever touched; the integration branch stays.
    pub(super) async fn remove_checks_worktree(
        &self,
        git: &Git<'_>,
        repository: &Path,
        worktree: &Path,
    ) -> Result<(), String> {
        let is_ours = worktree.parent()
            == Some(repository.join(".claude").join("worktrees").as_path())
            && worktree
                .file_name()
                .and_then(|name| name.to_str())
                .and_then(|name| name.strip_prefix("cm-goal-"))
                .map(|name| name.strip_suffix("-host").unwrap_or(name))
                .is_some_and(cm_proto::is_goal_id);
        if !is_ours {
            return Err("the checks worktree is not where Claude Manager put it".into());
        }
        let place = guest(worktree).ok_or("the worktree's path is not valid")?;
        let _turn = self.worktrees.cleanup(repository).await;
        if git.listed_worktree(repository, &place).await.is_none() {
            return Ok(());
        }
        let aside = Aside::new(worktree).ok_or("the worktree's path is not valid")?;
        let aside_place = guest(&aside.path).ok_or("the worktree's path is not valid")?;
        let is_aside = git.set_aside(repository, &place, &aside_place).await;
        let removed = git
            .run_within(
                repository,
                &["worktree", "remove", "--force", "--force", &place],
                super::worktrees::WORKTREE_LIMIT,
            )
            .await;
        if is_aside {
            git.clear_away(repository, &aside_place).await;
        }
        match removed {
            Ok(removed) if removed.code == Some(0) => Ok(()),
            Ok(removed) => Err(failed("git worktree remove", &removed)),
            Err(problem) => Err(problem),
        }
    }
}

/// The worktree and branch exactly as Claude Manager named them, or a refusal: a stored path
/// anywhere else is never handed to `git worktree remove`.
fn target(entry: &Entry) -> Result<Target, Refusal> {
    let refused =
        || not_now("the task's worktree is not where Claude Manager put it; remove it by hand");
    let branch = entry.job.branch.clone();
    let slug = naming::slug_of(&branch).ok_or_else(refused)?;
    let name = branch.rsplit('/').next().ok_or_else(refused)?;
    let is_branch_valid = limits::base(&branch).is_ok() && name.starts_with('t');
    let repository = entry.repository().ok_or_else(refused)?;
    let worktree = PathBuf::from(&entry.job.worktree);
    if !is_branch_valid || worktree != naming::worktree(&repository, slug, name) {
        return Err(refused());
    }
    let guest = guest(&worktree).ok_or_else(refused)?;
    Ok(Target {
        repository,
        worktree,
        guest,
        branch,
    })
}

fn guest(path: &Path) -> Option<String> {
    cm_instance::guest_path(path)
}

fn not_now(reason: &str) -> Refusal {
    Refusal::NotNow(reason.to_owned())
}
