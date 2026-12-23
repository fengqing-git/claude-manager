//! What runs on this computer for 協作, as a phone reads it: background jobs, build slots and
//! machines, worktrees, the agents and what a task changed. A worktree or a changed file goes by
//! an id made from where it is, never by its path; what a program prints is read as a tool's
//! output, lines that look like they hold a secret left out.

use cm_proto as local;
use cm_remote::api as phone;
use cm_remote::api::CrewCommandText;
use cm_remote::api::limits::{
    CREW_JOB_TAIL_BYTES, CREW_LINE_BYTES, CREW_PATH_BYTES, MAX_CREW_AGENT_ARGS,
    MAX_CREW_DISK_NAME_CHARS, MAX_CREW_DISKS, MAX_CREW_MACHINES,
};
use sha2::{Digest, Sha256};

use super::text::Places;
use super::{View, account, name_of, words};

/// Holders and waiters of build slots, and entries of one machine, a phone is shown.
const MAX_SLOT_USES: usize = 50;
/// Longest label of a slot or a machine's entry.
const MAX_LABEL_BYTES: usize = 256;

/// The id a phone names `place` by: the same for the same place, and nothing of it to read.
fn place_id(prefix: char, place: &str) -> String {
    let hash = Sha256::digest(place.as_bytes());
    let hex: String = hash
        .iter()
        .take(8)
        .map(|byte| format!("{byte:02x}"))
        .collect();
    format!("{prefix}{hex}")
}

/// A worktree's id, the same wherever it is listed.
pub(crate) fn worktree_id(path: &str) -> String {
    place_id('w', path)
}

/// A job's id as a phone may write it: `.` is not among the characters of an id.
pub(crate) fn job_id(job: &str) -> String {
    job.replace('.', "_")
}

/// The computer's id of the job a phone names.
pub(crate) fn job_from(job: &str) -> String {
    job.replacen('_', ".", 1)
}

/// A folder's own name, whichever way its path is written.
fn last_name(path: &str) -> String {
    let name = path
        .trim_end_matches(['/', '\\'])
        .rsplit(['/', '\\'])
        .next()
        .unwrap_or_default();
    name_of(name)
}

/// The last `most` bytes of `text`, from the start of a line where one is near.
fn tail(text: &str, most: usize) -> phone::CrewText {
    if text.len() <= most {
        return phone::CrewText {
            text: text.to_owned(),
            total: None,
        };
    }
    let mut start = text.len() - most;
    while !text.is_char_boundary(start) {
        start += 1;
    }
    let kept = &text[start..];
    let kept = kept
        .split_once('\n')
        .filter(|(first, rest)| first.len() < 256 && !rest.is_empty())
        .map_or(kept, |(_, rest)| rest);
    phone::CrewText {
        text: kept.to_owned(),
        total: Some(u32::try_from(text.len()).unwrap_or(u32::MAX)),
    }
}

/// Disks by name alone: where this computer mounts one is not a phone's to read.
fn shown_disks(places: &Places, disks: &[local::CrewDisk]) -> Vec<phone::CrewDisk> {
    disks
        .iter()
        .take(MAX_CREW_DISKS)
        .map(|disk| phone::CrewDisk {
            name: places.plain_line(&disk.name, MAX_CREW_DISK_NAME_CHARS),
            free_bytes: disk.free_bytes,
            total_bytes: disk.total_bytes,
            has_project: disk.has_project,
            is_network: disk.is_network,
            is_low: disk.is_low,
        })
        .collect()
}

impl View {
    /// What a phone with `crew2` reads of it; a phone with `crew3` reads it whole.
    pub(crate) fn job(&self, job: &local::CrewJob) -> phone::CrewJob {
        self.shown_to_crew2(self.job_made(job))
    }

    fn job_made(&self, job: &local::CrewJob) -> phone::CrewJob {
        let local::CrewJob {
            id,
            project,
            goal,
            task,
            command,
            is_detached,
            state,
            exit_code,
            is_stopped,
            started_at,
            ended_at,
            tail: printed,
            pid,
            // Where on this computer: never a phone's to read.
            log: _,
        } = job;
        let worktree = task
            .as_deref()
            .and_then(|task| self.crew.open_view(task))
            .and_then(|task| task.worktree);
        let places = self.places_in(project).and_worktree(worktree.as_deref());
        phone::CrewJob {
            id: job_id(id),
            project: project.clone(),
            goal: goal.clone(),
            task: task.clone(),
            command: CrewCommandText::of(&places.output(command)),
            is_detached: *is_detached,
            state: words::job_state(*state),
            // A phone calls any code but 0 a failure, and being stopped is none.
            exit_code: exit_code.filter(|_| !is_stopped),
            started_at: *started_at,
            ended_at: *ended_at,
            tail: printed
                .as_deref()
                .map(|printed| tail(&places.output(printed), CREW_JOB_TAIL_BYTES)),
            pid: pid.filter(|_| *state == local::CrewJobState::Running),
        }
    }

    /// What the project's status command said is read as untrusted words.
    /// What a phone with `crew2` reads of it; a phone with `crew3` reads it whole.
    pub(crate) fn machines(&self, machines: &local::CrewMachines) -> phone::CrewMachines {
        self.shown_to_crew2(self.machines_made(machines))
    }

    fn machines_made(&self, machines: &local::CrewMachines) -> phone::CrewMachines {
        let local::CrewMachines {
            project,
            build_slots,
            machines,
            problem,
            checked_at,
            has_command,
            chats,
            disks,
        } = machines;
        let places = self.places_in(project);
        let label = |label: &str| places.plain(label, MAX_LABEL_BYTES);
        let slot = |used: &local::CrewSlotUse| phone::CrewSlotUse {
            name: name_of(&used.name),
            account: used.account.map(account),
            task: used.task.clone(),
            label: used.label.as_deref().map(label),
            since: used.since,
        };
        let entry = |entry: &local::CrewMachineEntry| phone::CrewMachineEntry {
            label: label(&entry.label),
            task: entry.task.as_deref().map(name_of),
            since: entry.since,
        };
        phone::CrewMachines {
            project: project.clone(),
            build_slots: phone::CrewBuildSlots {
                slots: build_slots.slots,
                running: build_slots
                    .running
                    .iter()
                    .take(MAX_SLOT_USES)
                    .map(slot)
                    .collect(),
                queued: build_slots
                    .queued
                    .iter()
                    .take(MAX_SLOT_USES)
                    .map(slot)
                    .collect(),
            },
            machines: machines
                .iter()
                .take(MAX_CREW_MACHINES)
                .map(|machine| phone::CrewMachine {
                    name: label(&machine.name),
                    slots: machine.slots,
                    running: machine
                        .running
                        .iter()
                        .take(MAX_SLOT_USES)
                        .map(entry)
                        .collect(),
                    queued: machine
                        .queued
                        .iter()
                        .take(MAX_SLOT_USES)
                        .map(entry)
                        .collect(),
                    disks: shown_disks(&places, &machine.disks),
                })
                .collect(),
            problem: problem
                .as_deref()
                .map(|problem| places.plain(problem, CREW_LINE_BYTES)),
            checked_at: *checked_at,
            has_command: *has_command,
            chats: chats.map(|chats| phone::CrewChatSeats {
                in_use: chats.in_use,
                limit: chats.limit,
                waiting: chats.waiting,
            }),
            disks: shown_disks(&places, disks),
        }
    }

    pub(crate) fn worktree(&self, entry: &local::CrewWorktreeEntry) -> phone::CrewWorktree {
        let local::CrewWorktreeEntry {
            path,
            branch,
            task,
            goal,
            title,
            state,
            is_merged,
            bytes,
            changed_at,
        } = entry;
        phone::CrewWorktree {
            id: worktree_id(path),
            name: last_name(path),
            branch: branch.as_deref().map(name_of),
            task: task.clone(),
            goal: goal.clone(),
            title: title
                .as_deref()
                .map(|title| self.places().line(title, CREW_LINE_BYTES)),
            state: words::worktree_state(*state),
            is_merged: *is_merged,
            bytes: *bytes,
            changed_at: *changed_at,
        }
    }

    pub(crate) fn old_worktrees(
        &self,
        project: &str,
        old: &local::CrewOldWorktrees,
    ) -> phone::CrewOldWorktrees {
        let places = self.places_in(project);
        phone::CrewOldWorktrees {
            project: project.to_owned(),
            tasks: old
                .tasks
                .iter()
                .take(cm_remote::api::limits::MAX_CREW_OLD_WORKTREES)
                .map(|one| phone::CrewOldWorktree {
                    task: one.task.clone(),
                    title: places.line(&one.title, CREW_LINE_BYTES),
                    folder: last_name(&one.folder),
                    kept: one
                        .kept
                        .as_deref()
                        .map(|kept| places.plain(kept, CREW_LINE_BYTES)),
                })
                .collect(),
            total: old.total,
            is_agreed: old.is_agreed,
        }
    }

    /// What runs is shown, the home folder written `~`; nothing of it is set from a phone.
    pub(crate) fn agent(&self, agent: &local::HostAgent) -> phone::CrewAgent {
        let local::HostAgent {
            id,
            name,
            kind,
            cli,
            program,
            args,
            model,
            effort,
            concurrency,
            version,
            problem,
            codex_home,
        } = agent;
        let places = self.places();
        phone::CrewAgent {
            id: id.clone(),
            name: name_of(name),
            kind: words::worker_kind(agent_kind(*kind)),
            cli: cli.as_ref().map(|cli| name_of(&cli.name)),
            program: CrewCommandText::of(&places.words(program)),
            args: args
                .iter()
                .filter(|_| *kind == local::HostAgentKind::Custom)
                .take(MAX_CREW_AGENT_ARGS)
                .map(|arg| CrewCommandText::of(&places.words(arg)))
                .collect(),
            codex_home: codex_home
                .as_deref()
                .map(|home| places.line(home, CREW_PATH_BYTES)),
            model: model.as_deref().map(name_of),
            effort: effort.as_deref().map(name_of),
            concurrency: *concurrency,
            version: version
                .as_deref()
                .map(|version| places.plain(version, MAX_LABEL_BYTES)),
            problem: problem
                .as_deref()
                .map(|problem| places.plain(problem, CREW_LINE_BYTES)),
        }
    }

    pub(crate) fn diff_file(&self, task: &str, file: &local::CrewDiffFile) -> phone::CrewDiffFile {
        let path = |path: &str| Places::default().line(path, CREW_PATH_BYTES);
        phone::CrewDiffFile {
            id: diff_file_id(task, &file.path),
            path: path(&file.path),
            from: file.from.as_deref().map(path),
            status: words::diff_status(file.status),
            added: file.added,
            removed: file.removed,
            is_binary: file.is_binary,
        }
    }

    /// One hunk, its lines as a tool's output reads.
    pub(crate) fn diff_hunk(
        &self,
        task: &local::CrewTask,
        hunk: &local::CrewDiffHunk,
    ) -> phone::CrewDiffHunk {
        let places = self.places_of(task);
        phone::CrewDiffHunk {
            old_start: hunk.old_start,
            old_lines: hunk.old_lines,
            new_start: hunk.new_start,
            new_lines: hunk.new_lines,
            lines: places.output_lines(&hunk.lines),
        }
    }
}

/// A changed file's id, the same in each list of the task's.
pub(crate) fn diff_file_id(task: &str, path: &str) -> String {
    place_id('f', &format!("{task}\0{path}"))
}

fn agent_kind(kind: local::HostAgentKind) -> local::TeamWorkerKind {
    match kind {
        local::HostAgentKind::Codex => local::TeamWorkerKind::Codex,
        local::HostAgentKind::ClaudeCode => local::TeamWorkerKind::ClaudeCode,
        local::HostAgentKind::Gemini => local::TeamWorkerKind::Gemini,
        local::HostAgentKind::Antigravity => local::TeamWorkerKind::Antigravity,
        local::HostAgentKind::Custom => local::TeamWorkerKind::Custom,
        local::HostAgentKind::Cli => local::TeamWorkerKind::Cli,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_place_goes_by_an_id_that_says_nothing_of_it() {
        let id = place_id('w', "/Users/me/.cm/trees/t1a2b3");
        assert_eq!(id, place_id('w', "/Users/me/.cm/trees/t1a2b3"));
        assert_ne!(id, place_id('w', "/Users/me/.cm/trees/t1a2b4"));
        assert_eq!(id.len(), 17);
        assert!(id.bytes().all(|byte| byte.is_ascii_alphanumeric()));
        assert_eq!(last_name("C:\\trees\\t1a2b3\\"), "t1a2b3");
        let job = "0b5e8f0e-3a3c-4e57-9d55-4b1f6c0c7e21.j12";
        assert!(cm_chat_proto::limits::is_valid_key(&job_id(job)));
        assert_eq!(job_from(&job_id(job)), job);
    }

    #[test]
    fn a_tail_keeps_the_last_lines() {
        let printed = format!("{}\nlast line", "x".repeat(5000));
        let kept = tail(&printed, 100);
        assert_eq!(kept.text, "last line");
        assert_eq!(kept.total, Some(5010));
        assert_eq!(tail("short", 100).total, None);
        let wide = "漢".repeat(2000);
        assert!(tail(&wide, 100).text.len() <= 100);
    }
}
