//! What the helper is told besides the task: an account's Claude Code through
//! `--append-system-prompt`, an agent on this computer ahead of the task or the same way. A
//! project may put its own in `.claude/cm-worker-instructions.md` (`template`), with
//! placeholders for what changes from task to task.

use std::path::Path;

use super::orders::review::{CHANGES_REQUESTED as SENT_BACK, CHECK_FAILED};

/// What a message starts with when a cross review sent the work back.
const CROSS_REVIEW: &str = "[Changes requested by a cross review";

/// Where and for whom the helper works; paths as the helper's Linux sees them.
pub(super) struct Assignment<'a> {
    pub(super) leader: &'a str,
    pub(super) helper: &'a str,
    pub(super) branch: &'a str,
    pub(super) worktree: &'a str,
    pub(super) base: &'a str,
    /// The project's own instructions (`template`), replacing the built-in ones.
    pub(super) template: Option<&'a str>,
}

/// The project's instructions for its workers, in the repository.
const TEMPLATE_FOLDER: &str = ".claude";
const TEMPLATE_FILE: &str = "cm-worker-instructions.md";
const MAX_TEMPLATE_BYTES: u64 = 16 * 1024;

pub(super) fn instructions(assignment: &Assignment<'_>) -> String {
    let Assignment {
        leader,
        helper,
        branch,
        worktree,
        base,
        template,
    } = assignment;
    let tools = messaging(leader);
    if let Some(template) = template {
        return render(template, assignment, &tools, &report_format(leader));
    }
    format!(
        "You are the Claude Code of the account \"{helper}\", working on a task that the \
         account \"{leader}\" handed to you through Claude Manager. Nobody watches this run: \
         decide sensibly and say what you assumed in your report, and ask (below) only for \
         material or a decision you must not guess.\n\
         \n\
         Where to work:\n\
         - Work only in the git worktree {worktree} on the branch {branch}, which starts \
           at {base}. Do not change files outside it, other branches, or the main checkout; \
           never work in .claude/worktrees/cm-goal-*, which belongs to Claude Manager.\n\
         - When you are done, commit your changes to {branch} with clear messages, with git \
           here in your own Linux (never through the `host` tools), as whoever git already \
           commits as: do not change git's user settings. Do not push, merge or rebase other \
           branches; \"{leader}\" reviews and merges.\n\
         \n\
         Testing:\n\
         - If you have the `host` tools (mcp__host__*) and this account builds on the user's \
           computer (Claude Manager says which when the session starts), build and run tests \
           there through them, with `cwd` set to {worktree}. Use random free ports for \
           servers, never fixed ones: other accounts test on the same computer at the same \
           time.\n\
         - Stop background jobs you started before you finish.\n\
         - Claude Manager follows your progress through your steps: run anything that takes \
           long in the background and check on it from time to time. After a long silence it \
           stops the run and asks you to check where things stand.\n\
         \n\
         {tools}\n\
         \n\
         {review}\n\
         \n\
         {report}",
        review = review(leader),
        report = report_format(leader),
    )
}

/// For an agent on this computer: the same, plus that it runs here as the user. Paths are
/// this computer's. `can_message`: it has the `task` tools.
pub(super) fn agent_instructions(assignment: &Assignment<'_>, can_message: bool) -> String {
    let Assignment {
        leader,
        helper,
        branch,
        worktree,
        base,
        template,
    } = assignment;
    let tools = if can_message {
        messaging(leader)
    } else {
        String::new()
    };
    if let Some(template) = template {
        return render(template, assignment, &tools, &report_format(leader));
    }
    format!(
        "You are \"{helper}\", an agent on the user's computer, working on a task that the \
         Claude Manager account \"{leader}\" handed to you. You run directly on this \
         computer, as the user, without a sandbox. Nobody watches this run: {asking}\n\
         \n\
         Where to work:\n\
         - Work only in the git worktree {worktree} on the branch {branch}, which starts \
           at {base}. Do not change files outside it, other branches, or the main checkout; \
           never work in .claude/worktrees/cm-goal-*, which belongs to Claude Manager.\n\
         - When you are done, commit your changes to {branch} with clear messages, as \
           whoever git already commits as: do not change git's user settings. Do not push, \
           merge or rebase other branches; \"{leader}\" reviews and merges.\n\
         \n\
         Testing:\n\
         - Build and run tests here, in {worktree}. Use random free ports for servers, never \
           fixed ones: other agents and accounts test on this computer at the same time.\n\
         - Stop background processes you started before you finish.\n\
         - Claude Manager follows your progress through your steps: run anything that takes \
           long in the background and check on it from time to time. After a long silence it \
           stops the run and asks you to check where things stand.\n\
         \n\
         {tools}{review}\n\
         \n\
         {report}",
        asking = if can_message {
            "decide sensibly and say what you assumed in your report, and ask (below) only \
             for material or a decision you must not guess."
        } else {
            "do not ask questions, decide sensibly and say what you assumed in your report."
        },
        tools = if can_message {
            format!("{tools}\n\n")
        } else {
            String::new()
        },
        review = review(leader),
        report = report_format(leader),
    )
}

/// How the helper reaches the main account and the person: a message that does not stop it,
/// or a question that does.
fn messaging(leader: &str) -> String {
    format!(
        "Asking and talking to \"{leader}\" (MCP server `task`):\n\
         - When you lack material (a file, a key, access, a spec) or a decision that is not \
           yours to make, do not guess: use the tool ask, to owner (the person) or to main \
           (\"{leader}\"), with options when the choice is between known answers. Then end \
           your turn: the task stops, and the answer comes as a new message starting with \
           [Answer to your question].\n\
         - To tell \"{leader}\" something without stopping, use the tool \
           message_main_account: when the person asks you to pass something on to \
           \"{leader}\" or have it assign you more work, or when you are blocked. It returns at \
           once; do not wait for an answer. Carry on with sensible assumptions, or end your \
           turn if you cannot go on.\n\
         - An answer from \"{leader}\" comes as a new message starting with [Message from the \
           main account that handed you this task]."
    )
}

/// The project's own instructions with the placeholders filled in, in one pass so that what
/// fills them is never read as a placeholder. The `task` tools' part is added at the end when
/// the template does not place it.
fn render(template: &str, assignment: &Assignment<'_>, tools: &str, report: &str) -> String {
    let values = [
        ("main_account", assignment.leader),
        ("helper", assignment.helper),
        ("branch", assignment.branch),
        ("worktree", assignment.worktree),
        ("base", assignment.base),
        ("tools", tools),
        ("report", report),
    ];
    let mut text = String::with_capacity(template.len());
    let mut rest = template;
    while let Some(start) = rest.find("{{") {
        text.push_str(&rest[..start]);
        let after = &rest[start + 2..];
        let filled = after.find("}}").and_then(|end| {
            let name = after[..end].trim();
            values
                .iter()
                .find(|(known, _)| *known == name)
                .map(|(_, value)| (*value, end))
        });
        match filled {
            Some((value, end)) => {
                text.push_str(value);
                rest = &after[end + 2..];
            }
            None => {
                text.push_str("{{");
                rest = after;
            }
        }
    }
    text.push_str(rest);
    // Review reads the report, and the task tools are how a worker asks: both stay, at the
    // end, when the template does not place them.
    for (name, part) in [("report", report), ("tools", tools)] {
        if !part.is_empty() && !places(template, name) {
            text.push_str("\n\n");
            text.push_str(part);
        }
    }
    text
}

/// Whether the template has the placeholder `name`, spaces inside the braces allowed.
fn places(template: &str, name: &str) -> bool {
    let mut rest = template;
    while let Some(start) = rest.find("{{") {
        let after = &rest[start + 2..];
        match after.find("}}") {
            Some(end) if after[..end].trim() == name => return true,
            Some(_) | None => rest = after,
        }
    }
    false
}

/// The project's instructions for its workers: `.claude/cm-worker-instructions.md` at the
/// top of `repository`, a regular file of at most 16 KiB. Links are not followed: a worker
/// that can change the repository must not make Claude Manager read another file.
pub(super) async fn template(repository: &Path) -> Option<String> {
    let repository = repository.to_owned();
    tokio::task::spawn_blocking(move || match read_template(&repository) {
        Ok(text) => text,
        Err(error) => {
            tracing::warn!(error = %error, "could not read the project's worker instructions");
            None
        }
    })
    .await
    .ok()
    .flatten()
}

fn read_template(repository: &Path) -> std::io::Result<Option<String>> {
    use std::io::Read;
    let mut file = match open_template(repository) {
        Ok(file) => file,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(None),
        Err(error) => return Err(error),
    };
    let metadata = file.metadata()?;
    if !metadata.is_file() || metadata.len() > MAX_TEMPLATE_BYTES {
        return Err(std::io::Error::new(
            std::io::ErrorKind::InvalidData,
            "not a regular file of at most 16 KiB",
        ));
    }
    let mut bytes = Vec::new();
    (&mut file)
        .take(MAX_TEMPLATE_BYTES + 1)
        .read_to_end(&mut bytes)?;
    let text = String::from_utf8(bytes)
        .map_err(|_| std::io::Error::new(std::io::ErrorKind::InvalidData, "not UTF-8"))?;
    Ok((!text.trim().is_empty() && !text.contains('\0')).then_some(text))
}

#[cfg(unix)]
fn open_template(repository: &Path) -> std::io::Result<std::fs::File> {
    use nix::fcntl::{OFlag, open, openat};
    use nix::sys::stat::Mode;
    let folder = open(
        &repository.join(TEMPLATE_FOLDER),
        OFlag::O_RDONLY | OFlag::O_DIRECTORY | OFlag::O_NOFOLLOW | OFlag::O_CLOEXEC,
        Mode::empty(),
    )?;
    let file = openat(
        &folder,
        TEMPLATE_FILE,
        OFlag::O_RDONLY | OFlag::O_NOFOLLOW | OFlag::O_NONBLOCK | OFlag::O_CLOEXEC,
        Mode::empty(),
    )?;
    Ok(std::fs::File::from(file))
}

#[cfg(windows)]
fn open_template(repository: &Path) -> std::io::Result<std::fs::File> {
    let folder = repository.join(TEMPLATE_FOLDER);
    let path = folder.join(TEMPLATE_FILE);
    for part in [&folder, &path] {
        if std::fs::symlink_metadata(part)?.file_type().is_symlink() {
            return Err(std::io::Error::new(
                std::io::ErrorKind::InvalidInput,
                "a link",
            ));
        }
    }
    std::fs::File::open(path)
}

/// How the work is judged, and what comes back when it is not accepted.
fn review(leader: &str) -> String {
    format!(
        "Review:\n\
         - \"{leader}\" merges your branch, runs the tests and checks the task's acceptance \
           criteria, then accepts it or sends it back. Meet every criterion and run the \
           checks it names yourself before you finish.\n\
         - Work sent back comes as a new message starting with {SENT_BACK} (from a review), \
           {CROSS_REVIEW} (another AI reviewed it) or {CHECK_FAILED} (the project's check \
           failed on it): fix every point on the same branch, commit, and report again in the \
           same form, answering each point."
    )
}

fn report_format(leader: &str) -> String {
    format!(
        "Your final message is your report for \"{leader}\", in this form:\n\
         ## What I did\n\
         ## Files changed\n\
         ## How I verified it\n\
         ## Results\n\
         ## Open items\n\
         Under Results, go through the acceptance criteria one by one. Keep it factual and \
         short; include exact commands and failing output where it matters."
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names_the_main_account_the_worktree_and_the_report_format() {
        let text = instructions(&Assignment {
            leader: "Demo",
            helper: "Demo1",
            branch: "cm/demo1/t7k2a",
            worktree: "/Users/me/repo/.claude/worktrees/cm-demo1-t7k2a",
            base: "0123abcd",
            template: None,
        });
        assert!(text.contains("\"Demo\" handed to you"));
        assert!(text.contains("worktree /Users/me/repo/.claude/worktrees/cm-demo1-t7k2a"));
        assert!(text.contains("commit your changes to cm/demo1/t7k2a"));
        assert!(text.contains("random free ports"));
        assert!(text.contains("never work in .claude/worktrees/cm-goal-*"));
        assert!(text.contains(CROSS_REVIEW));
        assert!(text.contains("in the background and check on it"));
        assert!(text.contains("message_main_account"));
        for heading in [
            "What I did",
            "Files changed",
            "How I verified it",
            "Results",
            "Open items",
        ] {
            assert!(text.contains(heading), "{heading}");
        }
    }

    #[test]
    fn helpers_learn_how_their_work_is_reviewed() {
        let assignment = Assignment {
            leader: "Demo",
            helper: "Codex",
            branch: "cm/codex/t7k2a",
            worktree: "/repo/.claude/worktrees/cm-codex-t7k2a",
            base: "0123abcd",
            template: None,
        };
        for text in [
            instructions(&assignment),
            agent_instructions(&assignment, false),
        ] {
            assert!(text.contains("acceptance criteria"), "{text}");
            assert!(text.contains(SENT_BACK), "{text}");
            assert!(text.contains("same branch"), "{text}");
        }
    }

    #[test]
    fn helpers_with_the_task_tools_ask_instead_of_guessing() {
        let assignment = Assignment {
            leader: "Demo",
            helper: "Codex",
            branch: "cm/codex/t7k2a",
            worktree: "/repo/.claude/worktrees/cm-codex-t7k2a",
            base: "0123abcd",
            template: None,
        };
        for text in [
            instructions(&assignment),
            agent_instructions(&assignment, true),
        ] {
            assert!(text.contains("use the tool ask"), "{text}");
            assert!(text.contains("[Answer to your question]"), "{text}");
            assert!(!text.contains("do not ask questions"), "{text}");
            assert!(
                text.contains("After a long silence it stops the run"),
                "{text}"
            );
        }
        let without = agent_instructions(&assignment, false);
        assert!(without.contains("do not ask questions"));
        assert!(!without.contains("tool ask"));
    }

    #[test]
    fn a_project_template_replaces_the_instructions_and_keeps_the_tools() {
        let template = "Work for {{main_account}} as {{ helper }} on {{branch}} in {{worktree}} \
            from {{base}}. Submit with ./submit.sh, never commit. {{unknown}} {{report}}";
        let assignment = Assignment {
            leader: "Demo",
            helper: "Lucky {{base}}",
            branch: "cm/lucky/t7k2a",
            worktree: "/repo/.claude/worktrees/cm-lucky-t7k2a",
            base: "0123abcd",
            template: Some(template),
        };
        let text = instructions(&assignment);
        assert!(
            text.starts_with(
                "Work for Demo as Lucky {{base}} on cm/lucky/t7k2a in \
             /repo/.claude/worktrees/cm-lucky-t7k2a from 0123abcd. Submit with ./submit.sh"
            ),
            "filled once: {text}"
        );
        assert!(text.contains("{{unknown}}"), "unknown placeholders stay");
        assert!(
            text.contains("## Open items"),
            "the report where it was placed"
        );
        assert!(
            !text.contains("commit your changes"),
            "the built-in text is gone"
        );
        assert!(
            text.ends_with(&messaging("Demo")),
            "the task tools at the end"
        );
        let placed = instructions(&Assignment {
            template: Some("Tools first:\n{{tools}}\nThen work."),
            ..assignment
        });
        assert!(placed.starts_with("Tools first:\n"));
        assert!(placed.ends_with(&report_format("Demo")), "{placed}");
        assert_eq!(placed.matches("use the tool ask").count(), 1);
        let agent = agent_instructions(
            &Assignment {
                template: Some("Only this."),
                ..assignment
            },
            false,
        );
        assert_eq!(
            agent,
            format!("Only this.\n\n{}", report_format("Demo")),
            "no tools to add, but the report review reads"
        );
    }

    #[test]
    fn a_template_without_the_report_still_asks_for_it_once() {
        let assignment = Assignment {
            leader: "Demo",
            helper: "Lucky",
            branch: "cm/lucky/t7k2a",
            worktree: "/repo/.claude/worktrees/cm-lucky-t7k2a",
            base: "0123abcd",
            template: Some("Use ./submit.sh, never commit."),
        };
        let text = instructions(&assignment);
        let report = report_format("Demo");
        assert_eq!(text.matches(&report).count(), 1, "{text}");
        assert!(
            text.find(&report) < text.find(&messaging("Demo")),
            "the report, then the task tools"
        );
        let spaced = instructions(&Assignment {
            template: Some("Report:\n{{ report }}\nDone."),
            ..assignment
        });
        assert_eq!(
            spaced.matches(&report).count(),
            1,
            "placed, not added again"
        );
        assert!(places("a {{ report }} b", "report"));
        assert!(!places("a {{reports}} b {{", "report"));
    }

    #[tokio::test]
    async fn the_template_is_a_small_regular_file_in_the_repository() {
        let dir = tempfile::tempdir().unwrap();
        let repository = dir.path();
        assert_eq!(template(repository).await, None, "none by default");
        std::fs::create_dir_all(repository.join(".claude")).unwrap();
        let path = repository.join(".claude/cm-worker-instructions.md");
        std::fs::write(&path, "Submit with ./submit.sh").unwrap();
        assert_eq!(
            template(repository).await.as_deref(),
            Some("Submit with ./submit.sh")
        );
        std::fs::write(&path, "x".repeat(16 * 1024 + 1)).unwrap();
        assert_eq!(template(repository).await, None, "too large");
        std::fs::write(&path, "  \n").unwrap();
        assert_eq!(template(repository).await, None, "blank");
        #[cfg(unix)]
        {
            let secret = repository.join("secret.txt");
            std::fs::write(&secret, "do not read").unwrap();
            std::fs::remove_file(&path).unwrap();
            std::os::unix::fs::symlink(&secret, &path).unwrap();
            assert_eq!(template(repository).await, None, "a link to a file");
            std::fs::remove_file(&path).unwrap();
            let elsewhere = repository.join("elsewhere");
            std::fs::create_dir_all(&elsewhere).unwrap();
            std::fs::write(elsewhere.join("cm-worker-instructions.md"), "planted").unwrap();
            std::fs::remove_dir_all(repository.join(".claude")).unwrap();
            std::os::unix::fs::symlink(&elsewhere, repository.join(".claude")).unwrap();
            assert_eq!(template(repository).await, None, "a linked folder");
        }
    }

    #[test]
    fn agents_are_told_they_run_on_this_computer() {
        let assignment = Assignment {
            leader: "Demo",
            helper: "Codex",
            branch: "cm/codex/t7k2a",
            worktree: "/Users/me/repo/.claude/worktrees/cm-codex-t7k2a",
            base: "0123abcd",
            template: None,
        };
        let text = agent_instructions(&assignment, false);
        assert!(text.contains("You run directly on this computer"));
        assert!(text.contains("commit your changes to cm/codex/t7k2a"));
        assert!(text.contains("in /Users/me/repo/.claude/worktrees/cm-codex-t7k2a"));
        assert!(!text.contains("host"), "agents have no host tools");
        assert!(text.ends_with("matters."));
        assert!(text.contains("## Open items"));
        assert!(
            !text.contains("message_main_account"),
            "only with the tools"
        );
        let with_tools = agent_instructions(&assignment, true);
        assert!(with_tools.contains("message_main_account"));
    }
}
