//! A task's changes for the Changes view, compared by git in the account's Linux: no external
//! diff, no text conversion, no index writes; bounded.

use std::path::{Path, PathBuf};
use std::time::Duration;

use cm_proto::{CrewDiffFile, CrewDiffStatus, CrewWorkspace, MAX_CREW_DIFF_FILES};

use super::hunks;
use super::looks::Asked;
use super::place::task_place;
use super::start::{self, Start};
use super::trees::{Compare, Diffed};
use super::{GoalGit, LinuxRepos, Site, TaskGit, Urgency, is_object_id};
use crate::team::git::{NO_HOOKS, Unran, failed, plain};

const LIMIT: Duration = Duration::from_secs(60);
/// Most bytes of a list of changed files.
const MAX_LIST_BYTES: usize = 2 * 1024 * 1024;
/// Most bytes of one file's diff.
const MAX_FILE_BYTES: usize = 4 * 1024 * 1024;

/// `git diff` as it is read here, whatever the repository's settings say.
const DIFF: [&str; 14] = [
    "-c",
    NO_HOOKS,
    "-c",
    "core.quotePath=false",
    "--no-optional-locks",
    "diff",
    "--no-ext-diff",
    "--no-textconv",
    "--no-color",
    "--find-renames",
    "--find-copies",
    "--submodule=short",
    "--src-prefix=a/",
    "--dst-prefix=b/",
];

/// What is compared: the arguments before `--`, run in `cwd`.
struct Range {
    cwd: PathBuf,
    base: String,
    /// None: the files of the worktree.
    head: Option<String>,
    /// About those files.
    asked: Option<Asked>,
}

impl LinuxRepos {
    pub(super) async fn diff_task(
        &self,
        goal: GoalGit,
        task: TaskGit,
        compare: Compare,
        path: Option<String>,
    ) -> Result<Diffed, String> {
        if task.workspace == CrewWorkspace::Goal || task.branch.is_none() {
            return Ok(Diffed::default());
        }
        let site = self.site(&goal).await?;
        let range = self.range(&site, &goal, &task, compare).await?;
        let (names, is_names_cut) =
            read(&site, &range, &["--name-status", "-z"], &[], MAX_LIST_BYTES).await?;
        let (counts, is_counts_cut) =
            read(&site, &range, &["--numstat", "-z"], &[], MAX_LIST_BYTES).await?;
        let mut files = hunks::files(&names, &counts);
        let tracked = files.len();
        let mut is_new_cut = false;
        if let Some(asked) = &range.asked {
            let (new, is_cut) = untracked(&site, &range.cwd, asked).await?;
            is_new_cut = is_cut;
            files.extend(new);
        }
        let asked = path.and_then(|path| files.iter().position(|file| file.path == path));
        let asked = asked.map(|at| (files[at].clone(), at >= tracked));
        let mut diffed = Diffed {
            is_cut: is_names_cut
                || is_counts_cut
                || is_new_cut
                || files.len() > MAX_CREW_DIFF_FILES,
            base: Some(range.base.clone()),
            head: range.head.clone(),
            ..Diffed::default()
        };
        files.truncate(MAX_CREW_DIFF_FILES);
        diffed.files = files;
        let Some((file, is_new)) = asked else {
            return Ok(diffed);
        };
        diffed.path = Some(file.path.clone());
        if file.is_binary {
            diffed.is_binary = true;
            return Ok(diffed);
        }
        let options = ["--unified=3", "--inter-hunk-context=0"];
        let (text, is_text_cut) = if is_new {
            let args = [&options[..], &["--no-index", "--", "/dev/null", &file.path]].concat();
            run_diff(&site, &range.cwd, &args, MAX_FILE_BYTES, None).await?
        } else {
            let paths: Vec<String> = std::iter::once(&file.path)
                .chain(&file.from)
                .map(|path| format!(":(top,literal){path}"))
                .collect();
            read(&site, &range, &options, &paths, MAX_FILE_BYTES).await?
        };
        let parsed = hunks::hunks(&text, file.from.as_deref(), is_text_cut);
        diffed.hunks = parsed.hunks;
        diffed.is_binary = parsed.is_binary;
        diffed.is_cut |= parsed.is_cut;
        Ok(diffed)
    }

    async fn range(
        &self,
        site: &Site<'_>,
        goal: &GoalGit,
        task: &TaskGit,
        compare: Compare,
    ) -> Result<Range, String> {
        let (worktree, branch) = task_place(&site.repository, task);
        let repo = site.here();
        // Compared as it stands, none of its work went in yet.
        let is_finished = compare != Compare::Open;
        let head = match compare {
            Compare::Merge { commit } => {
                let head = resolve(site, &commit).await?;
                let base = repo
                    .commit_of(&format!("{head}^1"))
                    .await?
                    .ok_or("the merge commit has no parent")?;
                return Ok(Range {
                    cwd: site.repository.clone(),
                    base,
                    head: Some(head),
                    asked: None,
                });
            }
            Compare::Upto { head } => resolve(site, &head).await?,
            Compare::Open if self.is_listed(site, &worktree).await? => {
                let asked = site.asking(&worktree).await;
                let head = site
                    .repo(&worktree)
                    .commit_of("HEAD")
                    .await?
                    .ok_or("its worktree has no commit")?;
                let base = start_of(site, goal, task, &head, is_finished).await?;
                return Ok(Range {
                    cwd: worktree,
                    base,
                    head: None,
                    asked: Some(asked),
                });
            }
            Compare::Open | Compare::Branch => repo
                .branch_commit(&branch)
                .await?
                .ok_or_else(|| format!("its branch {branch} is gone"))?,
        };
        let base = start_of(site, goal, task, &head, is_finished).await?;
        Ok(Range {
            cwd: site.repository.clone(),
            base,
            head: Some(head),
            asked: None,
        })
    }
}

async fn resolve(site: &Site<'_>, commit: &str) -> Result<String, String> {
    let gone = || "the commit to compare is not in the repository".to_owned();
    if !is_object_id(commit) {
        return Err(gone());
    }
    site.here().commit_of(commit).await?.ok_or_else(gone)
}

/// Where the changes of `head` start: as for what a task changed; when the starts part, where it
/// left the goal's branch, which it may have merged since it started; else where it started.
async fn start_of(
    site: &Site<'_>,
    goal: &GoalGit,
    task: &TaskGit,
    head: &str,
    is_finished: bool,
) -> Result<String, String> {
    let base = task.base.as_deref();
    if let Start::At(start) = start::find(site, goal, base, head, is_finished).await? {
        return Ok(start);
    }
    if let Some(branch) = &goal.placed.branch {
        let into = format!("refs/heads/{branch}");
        let ran = site
            .here()
            .run(&site.repository, &["merge-base", &into, head], LIMIT)
            .await?;
        let found = ran.stdout.trim();
        // The goal's branch has all of it once it is merged.
        if ran.code == Some(0) && is_object_id(found) && found != head {
            return Ok(found.to_owned());
        }
    }
    task.base
        .clone()
        .filter(|base| is_object_id(base))
        .ok_or_else(|| "where its changes start is not known".to_owned())
}

/// What the diff of `range` prints, and whether there was more than `max` bytes.
async fn read(
    site: &Site<'_>,
    range: &Range,
    options: &[&str],
    paths: &[String],
    max: usize,
) -> Result<(String, bool), String> {
    let mut args: Vec<&str> = options.to_vec();
    args.push(&range.base);
    args.extend(range.head.as_deref());
    args.push("--");
    args.extend(paths.iter().map(String::as_str));
    // One file's diff looks at no other.
    let asked = range.asked.as_ref().filter(|_| paths.is_empty());
    run_diff(site, &range.cwd, &args, max, asked).await
}

async fn run_diff(
    site: &Site<'_>,
    cwd: &Path,
    args: &[&str],
    max: usize,
    asked: Option<&Asked>,
) -> Result<(String, bool), String> {
    let args: Vec<&str> = DIFF.iter().chain(args).copied().collect();
    let git = site.git();
    let git = git.run_capped(cwd, &args, plain(), LIMIT, max);
    let ran = site
        .look(cwd, &args, asked, Urgency::Waited, git)
        .await
        .map_err(Unran::into_text)?;
    // Comparing two files outside the index says "they differ" with 1.
    let is_differing = ran.code == Some(1) && args.contains(&"--no-index");
    if ran.code != Some(0) && !is_differing {
        return Err(failed("git diff", &ran));
    }
    let is_cut = ran.stdout.len() >= max;
    Ok((ran.stdout.clone(), is_cut))
}

/// The new files git does not follow yet, which `git diff` leaves out, and whether there were
/// more than can be listed. Their lines are not counted.
async fn untracked(
    site: &Site<'_>,
    cwd: &Path,
    asked: &Asked,
) -> Result<(Vec<CrewDiffFile>, bool), String> {
    let args = [
        "-c",
        NO_HOOKS,
        "--no-optional-locks",
        "ls-files",
        "--others",
        "--exclude-standard",
        "-z",
    ];
    let git = site.git();
    let git = git.run_capped(cwd, &args, plain(), LIMIT, MAX_LIST_BYTES);
    let ran = site
        .look(cwd, &args, Some(asked), Urgency::Waited, git)
        .await
        .map_err(Unran::into_text)?;
    if ran.code != Some(0) {
        return Err(failed("git ls-files", &ran));
    }
    let is_cut = ran.stdout.len() >= MAX_LIST_BYTES;
    // A name cut off has no end; one this computer cannot write is left out.
    let whole = ran.stdout.rfind('\0').map_or("", |end| &ran.stdout[..end]);
    let files = whole
        .split('\0')
        .filter(|path| {
            !path.is_empty() && !path.ends_with('/') && !path.contains(char::REPLACEMENT_CHARACTER)
        })
        .take(MAX_CREW_DIFF_FILES + 1)
        .map(|path| CrewDiffFile {
            path: path.to_owned(),
            from: None,
            status: CrewDiffStatus::Added,
            added: None,
            removed: None,
            is_binary: false,
        })
        .collect();
    Ok((files, is_cut))
}
