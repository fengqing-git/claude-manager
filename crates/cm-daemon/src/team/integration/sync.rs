//! Bringing the work branch's new commits (監工's own small work, the person's) into the
//! integration branch before each merge and each task's start
//! (`docs/team-dispatch.md`〈建立與任務的起點〉, 〈預設決定〉 12). The work branch is read as a ref,
//! never as what the folder has checked out, and the folder is never touched.

use cm_proto::{MAX_MERGE_NOTE_CHARS, TeamIntegration, TeamIntegrationProblem};

use super::super::Team;
use super::super::stream;
use super::commands::{Merged, Repo};
use super::{Key, news, record};

impl Team {
    /// Brings the work branch in: nothing when the branch has it already, a fast-forward when
    /// the branch is behind it, a merge commit otherwise. A conflict is not merged: the branch
    /// says so (`sync_conflict`) and 監工 hears of it once per work branch commit. `about` is
    /// the task whose conversation hears it, when the branch has no item yet.
    pub(super) async fn sync(
        &self,
        integration: &mut TeamIntegration,
        repo: &Repo<'_>,
        about: Option<&str>,
    ) {
        let (Some(work), Some(head)) = (integration.work_branch.clone(), integration.head.clone())
        else {
            return;
        };
        let commit = match repo.branch_commit(&work).await {
            Ok(Some(commit)) => commit,
            Ok(None) => {
                tracing::info!(goal = integration.goal, "the work branch is gone");
                return;
            }
            Err(problem) => {
                tracing::warn!(
                    goal = integration.goal,
                    problem,
                    "could not read the work branch"
                );
                return;
            }
        };
        if integration.synced.as_deref() == Some(commit.as_str()) {
            return;
        }
        match self
            .bring_in(integration, repo, &work, &commit, &head)
            .await
        {
            Ok(None) => {
                integration.synced = Some(commit);
                if integration.problem == Some(TeamIntegrationProblem::SyncConflict) {
                    integration.problem = None;
                    integration.note = None;
                }
                self.keep(integration, &[]).await;
            }
            Ok(Some(files)) => {
                let note = file_lines(&files);
                let was_said = integration.problem == Some(TeamIntegrationProblem::SyncConflict)
                    && integration.note.as_deref() == Some(note.as_str());
                let is_new = self
                    .integration
                    .sync_told(&Key::of(integration), &commit, was_said);
                if !was_said {
                    integration.problem = Some(TeamIntegrationProblem::SyncConflict);
                    integration.note = Some(note);
                    self.keep(integration, &[]).await;
                }
                if is_new {
                    tracing::info!(
                        goal = integration.goal,
                        "the work branch conflicts with the integration branch"
                    );
                    let text = news::sync_conflict(
                        &work,
                        &commit,
                        &integration.branch,
                        &news::files(&files),
                    );
                    let about = about.map(str::to_owned).or_else(|| last_job(integration));
                    self.tell_lead(about.as_deref(), &text).await;
                }
            }
            Err(problem) => {
                tracing::warn!(
                    goal = integration.goal,
                    problem,
                    "could not bring the work branch in"
                );
            }
        }
    }

    /// Moves the branch to include `commit`; the files in conflict when it cannot.
    async fn bring_in(
        &self,
        integration: &mut TeamIntegration,
        repo: &Repo<'_>,
        work: &str,
        commit: &str,
        head: &str,
    ) -> Result<Option<Vec<String>>, String> {
        if repo.is_ancestor(commit, head).await? {
            return Ok(None);
        }
        let new = if repo.is_ancestor(head, commit).await? {
            commit.to_owned()
        } else {
            match repo.merge_tree(head, commit).await? {
                Merged::Conflict(listed) => return Ok(Some(listed.files)),
                Merged::Clean(tree) => {
                    let subject = format!("Merge {work} into {}", integration.branch);
                    let body = format!(
                        "Claude Manager brought {work} ({}) into {}.",
                        record::short(commit),
                        integration.branch
                    );
                    repo.commit_tree(&tree, head, commit, &subject, &body)
                        .await?
                }
            }
        };
        let reflog = format!("Claude Manager: bring in {work}");
        if !repo
            .move_branch(&integration.branch, &new, head, &reflog)
            .await?
        {
            return Err("the integration branch moved meanwhile".into());
        }
        integration.head = Some(new);
        Ok(None)
    }
}

/// A sync conflict's note: one file a line, as many whole lines as fit.
fn file_lines(files: &[String]) -> String {
    let mut note = String::new();
    for file in files {
        let line = stream::clean(file, MAX_MERGE_NOTE_CHARS);
        let needed = note.chars().count() + usize::from(!note.is_empty()) + line.chars().count();
        if needed > MAX_MERGE_NOTE_CHARS {
            break;
        }
        if !note.is_empty() {
            note.push('\n');
        }
        note.push_str(&line);
    }
    note
}

/// The task whose conversation hears goal-wide news: the latest one the queue took.
pub(super) fn last_job(integration: &TeamIntegration) -> Option<String> {
    integration
        .items
        .iter()
        .max_by_key(|item| (item.at, item.queued_at))
        .map(|item| item.job.clone())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_sync_conflict_lists_one_file_a_line_within_the_note() {
        let files = vec!["src/a.rs".to_owned(), "b\nc".to_owned()];
        assert_eq!(file_lines(&files), "src/a.rs\nb c");
        let many: Vec<String> = (0..100)
            .map(|n| format!("src/module_{n}/file.rs"))
            .collect();
        let note = file_lines(&many);
        assert!(note.chars().count() <= MAX_MERGE_NOTE_CHARS);
        assert!(note.lines().all(|line| line.starts_with("src/module_")));
    }
}
