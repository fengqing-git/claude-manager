//! A helper's report: kept whole on this computer, handed back to the main account cut to its
//! limit. A team's task keeps its files (report, live events, a catalog agent's task text) in
//! its team's folder, `teams/<team>/tasks`, so that they outlive the account that handed it
//! out; any other task in its main account's, `instances/<leader>/team`.

use std::io::{self, Read, Write};
use std::path::{Path, PathBuf};

use cm_model::InstanceId;
use cm_proto::TeamJob;

use super::limits::{MAX_REPORT_CHARS, MAX_SUMMARY_CHARS};

/// Largest report kept; the stream's line limit already bounds it.
const MAX_FILE_BYTES: u64 = 8 * 1024 * 1024;

/// `instances/<leader>/team`: the reports and the call log of one main account.
pub(super) fn folder(instances: &Path, leader: InstanceId) -> PathBuf {
    instances.join(leader.to_string()).join("team")
}

/// `teams/<team>/tasks`, beside the team's own files; `None` for an id that is not a team's.
fn team_folder(instances: &Path, team: &str) -> Option<PathBuf> {
    let data = instances.parent()?;
    cm_proto::is_team_id(team).then(|| data.join("teams").join(team).join("tasks"))
}

/// Where task `job`'s files are kept.
pub(super) fn task_folder(instances: &Path, job: &TeamJob) -> PathBuf {
    job.place
        .as_ref()
        .filter(|place| !place.is_legacy)
        .and_then(|place| team_folder(instances, &place.team))
        .unwrap_or_else(|| folder(instances, job.leader))
}

/// Moves what a team's task kept in its main account's folder, before teams kept their own,
/// into its team's folder; what is there already stays. Blocking.
pub(super) fn move_to_team(instances: &Path, job: &TeamJob) {
    let (from, to) = (folder(instances, job.leader), task_folder(instances, job));
    if from == to {
        return;
    }
    let id = &job.id;
    let names = [
        format!("{id}.md"),
        format!("{id}.events.jsonl"),
        format!("{id}.events.old.jsonl"),
    ];
    for name in names {
        let (old, new) = (from.join(&name), to.join(&name));
        let is_there = std::fs::symlink_metadata(&old).is_ok_and(|meta| meta.is_file());
        if !is_there || new.exists() {
            continue;
        }
        let moved = std::fs::create_dir_all(&to).and_then(|()| std::fs::rename(&old, &new));
        if let Err(error) = moved {
            tracing::warn!(job = %id, error = %crate::errors::Chain(&error), "could not move a team task's file to its team");
        }
    }
}

fn file(folder: &Path, job: &str) -> PathBuf {
    folder.join(format!("{job}.md"))
}

/// The report as the main account gets it: whole up to the limit, otherwise its start and
/// end with a marker between them.
pub(super) fn returned(report: &str) -> String {
    let count = report.chars().count();
    if count <= MAX_REPORT_CHARS {
        return report.to_owned();
    }
    let marker = format!(
        "\n\n[… {} characters left out; Claude Manager keeps the whole report …]\n\n",
        count - MAX_REPORT_CHARS
    );
    let room = MAX_REPORT_CHARS.saturating_sub(marker.chars().count());
    let head = room * 2 / 3;
    let tail = room - head;
    let mut cut: String = report.chars().take(head).collect();
    cut.push_str(&marker);
    cut.extend(report.chars().skip(count - tail));
    cut
}

pub(super) fn summary(report: &str) -> String {
    report.chars().take(MAX_SUMMARY_CHARS).collect()
}

/// Keeps `report` in `folder`, the task's ([`task_folder`]). Blocking.
pub(super) fn save(folder: &Path, job: &str, report: &str) -> io::Result<()> {
    std::fs::create_dir_all(folder)?;
    let mut temporary = tempfile::NamedTempFile::new_in(folder)?;
    temporary.write_all(report.as_bytes())?;
    temporary.as_file().sync_all()?;
    temporary
        .persist(file(folder, job))
        .map_err(|error| error.error)?;
    Ok(())
}

/// Blocking; `None` when there is none.
pub(super) fn load(folder: &Path, job: &str) -> Option<String> {
    let file = std::fs::File::open(file(folder, job)).ok()?;
    let mut text = String::new();
    file.take(MAX_FILE_BYTES).read_to_string(&mut text).ok()?;
    Some(text)
}

/// Blocking.
pub(super) fn remove(folder: &Path, job: &str) {
    match std::fs::remove_file(file(folder, job)) {
        Ok(()) => {}
        Err(error) if error.kind() == io::ErrorKind::NotFound => {}
        Err(error) => {
            tracing::warn!(job, error = %crate::errors::Chain(&error), "could not remove a task report");
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn short_reports_come_back_whole() {
        assert_eq!(returned("## Done"), "## Done");
        let exact = "é".repeat(MAX_REPORT_CHARS);
        assert_eq!(returned(&exact), exact);
    }

    #[test]
    fn long_reports_keep_their_start_and_end() {
        let report = format!("START{}END", "界".repeat(MAX_REPORT_CHARS * 2));
        let cut = returned(&report);
        assert_eq!(cut.chars().count(), MAX_REPORT_CHARS);
        assert!(cut.starts_with("START"));
        assert!(cut.ends_with("END"));
        assert!(cut.contains("characters left out"));
        assert_eq!(summary(&report).chars().count(), MAX_SUMMARY_CHARS);
    }

    #[test]
    fn reports_are_saved_loaded_and_removed() {
        let dir = tempfile::tempdir().unwrap();
        assert!(load(dir.path(), "t0001").is_none());
        save(dir.path(), "t0001", "first").unwrap();
        save(dir.path(), "t0001", "second").unwrap();
        assert_eq!(load(dir.path(), "t0001").unwrap(), "second");
        remove(dir.path(), "t0001");
        remove(dir.path(), "t0001");
        assert!(load(dir.path(), "t0001").is_none());
    }

    #[test]
    fn a_teams_task_keeps_its_files_with_its_team_and_moves_old_ones_there() {
        let dir = tempfile::tempdir().unwrap();
        let instances = dir.path().join("instances");
        let leader = InstanceId::generate();
        let mut job = crate::team::board::tests::entry(
            "t0001",
            leader,
            InstanceId::generate(),
            cm_proto::TeamJobState::Queued,
        )
        .job;
        job.place = None;
        assert_eq!(
            task_folder(&instances, &job),
            folder(&instances, leader),
            "an old task"
        );
        job.place = Some(cm_proto::TeamJobPlace {
            team: "gabc12".into(),
            role: Some("coding".into()),
            goal: None,
            progress: None,
            handovers: 0,
            is_legacy: false,
            work: None,
            placement: None,
            flow: cm_proto::TeamJobFlow::default(),
        });
        let team = dir.path().join("teams").join("gabc12").join("tasks");
        assert_eq!(task_folder(&instances, &job), team);
        let old = folder(&instances, leader);
        std::fs::create_dir_all(&old).unwrap();
        std::fs::write(old.join("t0001.md"), "report").unwrap();
        std::fs::write(old.join("t0001.events.jsonl"), "{}").unwrap();
        move_to_team(&instances, &job);
        assert_eq!(load(&team, "t0001").as_deref(), Some("report"));
        assert!(team.join("t0001.events.jsonl").is_file());
        assert!(!old.join("t0001.md").exists(), "moved, not copied");
        job.place.as_mut().unwrap().team = "../x".into();
        assert_eq!(
            task_folder(&instances, &job),
            old,
            "only a team's id names its folder"
        );
    }
}
