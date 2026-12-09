//! The files a report names (`docs/crew.md`): in the project's folders and outside task
//! worktrees, so that the lead and the person can still open them once the worktrees are gone.
//! Members copy what is worth keeping into `.claude/crew-files/<task>/`, which git leaves out.

use std::collections::HashSet;
use std::path::{Component, PathBuf};
use std::sync::{Mutex, PoisonError};

use cm_proto::ApiError;

use super::card::Reading;
use crate::crew::Crew;
use crate::crew::directory::validate::invalid;
use crate::crew::waits::paths;

const DELIVERABLES: &str = ".claude/crew-files";
const WORKTREES: &str = ".claude/worktrees";
/// Most files a refusal names.
const MAX_NAMED: usize = 5;

/// The tasks whose last report was refused for its files: the next goes on without them.
#[derive(Default)]
pub(in crate::crew) struct Refused(Mutex<HashSet<String>>);

impl Refused {
    /// Whether `task` was not refused before.
    fn first(&self, task: &str) -> bool {
        self.lock().insert(task.to_owned())
    }

    fn clear(&self, task: &str) {
        self.lock().remove(task);
    }

    fn lock(&self) -> std::sync::MutexGuard<'_, HashSet<String>> {
        self.0.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

/// Where a task's report may point.
struct Places {
    repository: PathBuf,
    folders: Vec<PathBuf>,
    worktrees: Vec<PathBuf>,
}

impl Places {
    /// With links followed, as the files are compared.
    fn real(&self) -> Self {
        let real = |path: &PathBuf| paths::real(path).unwrap_or_else(|| path.clone());
        let repository = real(&self.repository);
        let mut worktrees: Vec<PathBuf> = self.worktrees.iter().map(real).collect();
        worktrees.push(repository.join(WORKTREES));
        Self {
            folders: self.folders.iter().map(real).collect(),
            repository,
            worktrees,
        }
    }

    fn can_open(&self, named: &str) -> bool {
        if named.contains("://") {
            return true;
        }
        let Some(path) = self.place(named) else {
            return false;
        };
        if self.worktrees.iter().any(|tree| path.starts_with(tree)) {
            return false;
        }
        path.starts_with(self.repository.join(DELIVERABLES))
            || self.folders.iter().any(|folder| path.starts_with(folder))
    }

    /// Where `named` is on this computer; `None` for what climbs out with `..` and for a link
    /// that leads nowhere. A relative path means the repository's file where there is one (and
    /// the deliverables folder); else it is one only in the member's worktree.
    fn place(&self, named: &str) -> Option<PathBuf> {
        let named = without_line(named.trim());
        let path = cm_instance::host_path(named).unwrap_or_else(|| PathBuf::from(named));
        if path
            .components()
            .any(|part| matches!(part, Component::ParentDir))
        {
            return None;
        }
        let path = if path.is_absolute() {
            path
        } else if path.starts_with(DELIVERABLES) || self.repository.join(&path).exists() {
            self.repository.join(path)
        } else {
            self.worktrees
                .first()
                .unwrap_or(&self.repository)
                .join(path)
        };
        paths::real(&path)
    }
}

/// `path:12` or `path:12:3` without its place in the file.
fn without_line(named: &str) -> &str {
    let mut path = named;
    for _ in 0..2 {
        match path.rsplit_once(':') {
            Some((head, tail))
                if !tail.is_empty() && tail.bytes().all(|byte| byte.is_ascii_digit()) =>
            {
                path = head;
            }
            _ => break,
        }
    }
    path
}

impl Crew {
    /// Refuses a report once when it names files that cannot be opened later; the next one goes
    /// on without them.
    pub(super) async fn check_report_files(
        &self,
        task: &str,
        reading: &mut Reading,
    ) -> Result<(), ApiError> {
        let found = match reading.files.is_empty() {
            true => None,
            false => self.report_places(task),
        };
        let Some((places, goal, repository)) = found else {
            self.report_files.clear(task);
            return Ok(());
        };
        let files = reading.files.clone();
        let (kept, left): (Vec<String>, Vec<String>) = tokio::task::spawn_blocking(move || {
            let places = places.real();
            files.into_iter().partition(|file| places.can_open(file))
        })
        .await
        .map_err(|_| ApiError::invalid_request("the report's files could not be checked"))?;
        let uses_deliverables = kept.iter().any(|file| file.contains(DELIVERABLES));
        if (!left.is_empty() || uses_deliverables)
            && let Err(error) = self.exclude_crew_files(&goal).await
        {
            tracing::warn!(task, %error, "could not keep report files out of git");
        }
        if left.is_empty() {
            self.report_files.clear(task);
            return Ok(());
        }
        if self.report_files.first(task) {
            let mut named: Vec<String> = left
                .iter()
                .take(MAX_NAMED)
                .map(|file| crate::team::stream::clean(file, 120))
                .collect();
            if left.len() > MAX_NAMED {
                named.push(format!("{} more", left.len() - MAX_NAMED));
            }
            return Err(invalid(
                "files",
                "outside",
                format!(
                    "not reported yet: the pilot and the user could not open these later (outside \
                     the project's folders, or in a worktree that goes): {}. Copy what they need \
                     into {repository}/{DELIVERABLES}/{task}/ and name the copies; code you \
                     changed need not be named. Then report again.",
                    named.join(", ")
                ),
            ));
        }
        self.report_files.clear(task);
        reading.keep_files(
            kept,
            &format!(
                "(Claude Manager left out {} named files that cannot be opened later: outside \
                 the project's folders, or in a worktree.)",
                left.len()
            ),
        );
        Ok(())
    }

    /// The places of a task's report, its goal, and the repository as members know it.
    fn report_places(&self, task: &str) -> Option<(Places, String, String)> {
        let state = self.state();
        let task = state.tasks.get(task)?;
        let goal = state.goals.get(&task.goal)?;
        let repository = goal
            .repository
            .clone()
            .unwrap_or_else(|| goal.folder.clone());
        let folders = state
            .project(&task.project)?
            .view
            .folders
            .iter()
            .map(PathBuf::from)
            .collect();
        let worktrees = [&task.worktree, &goal.worktree]
            .into_iter()
            .flatten()
            .map(PathBuf::from)
            .collect();
        let places = Places {
            repository: PathBuf::from(&repository),
            folders,
            worktrees,
        };
        Some((places, task.goal.clone(), repository))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn places() -> Places {
        Places {
            repository: PathBuf::from("/work/repo"),
            folders: vec![PathBuf::from("/work/repo"), PathBuf::from("/work/docs")],
            worktrees: vec![PathBuf::from("/work/repo/.claude/worktrees/cm-a-t1")],
        }
        .real()
    }

    #[test]
    fn files_in_the_project_and_outside_worktrees_can_be_opened_later() {
        let places = places();
        for named in [
            "/work/repo/README.md",
            "/work/repo/.claude/crew-files/t1/shot.png",
            ".claude/crew-files/t1/report.md",
            "/work/docs/plan.md:12",
            "/work/docs/plan.md:12:3",
            "https://example.com/build/1",
        ] {
            assert!(places.can_open(named), "{named}");
        }
        for named in [
            "src/main.rs",
            "/work/repo/.claude/worktrees/cm-a-t1/src/main.rs",
            "/work/repo/.claude/worktrees/cm-goal-o1/x",
            "/tmp/build/out.log",
            "/work/repo/../secret",
            "../x",
        ] {
            assert!(!places.can_open(named), "{named}");
        }
    }

    #[cfg(unix)]
    #[tokio::test(start_paused = true)]
    async fn a_report_naming_files_that_go_is_refused_once() {
        let fixture = crate::crew::tests::fixture().await;
        let (task, _run) = fixture.playing("Front").await;
        let arguments = serde_json::json!({
            "outcome": "succeeded",
            "summary": "Built it.",
            "files": ["/tmp/build/out.log", ".claude/crew-files/x/shot.png"],
        });
        let refused = fixture.member(&task, "report", arguments.clone()).await;
        let refused = refused.unwrap_err();
        assert!(
            refused.contains(&format!(".claude/crew-files/{task}/")),
            "{refused}"
        );
        assert!(refused.contains("/tmp/build/out.log"), "{refused}");

        fixture.member(&task, "report", arguments).await.unwrap();
        let detail = fixture.crew.task_detail(&task).await.unwrap();
        let report = detail.report.unwrap();
        assert!(report.contains("left out 1 named files"), "{report}");
        assert!(
            report.ends_with("Files:\n- .claude/crew-files/x/shot.png"),
            "{report}"
        );
    }

    #[cfg(unix)]
    #[test]
    fn links_are_followed_and_the_repositorys_files_are_its() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().canonicalize().unwrap();
        let (repo, outside) = (root.join("repo"), root.join("outside"));
        std::fs::create_dir_all(repo.join("src")).unwrap();
        std::fs::create_dir_all(&outside).unwrap();
        std::fs::write(repo.join("src/lib.rs"), "").unwrap();
        std::os::unix::fs::symlink(&outside, repo.join("link")).unwrap();
        std::os::unix::fs::symlink(outside.join("not-there"), repo.join("dead")).unwrap();
        let places = Places {
            repository: repo.clone(),
            folders: vec![repo.clone()],
            worktrees: vec![repo.join(".claude/worktrees/cm-a-t1")],
        }
        .real();
        let linked = repo.join("link/new.txt");
        assert!(!places.can_open(linked.to_str().unwrap()));
        // Refused alike whether or not what it names exists.
        assert!(!places.can_open(repo.join("dead").to_str().unwrap()));
        assert!(places.can_open(repo.join("new/file.txt").to_str().unwrap()));
        assert!(places.can_open("src/lib.rs:3"));
        assert!(!places.can_open("src/new.rs"));
    }
}
