//! What a conversation view knows beyond an ordinary share: the rules that say which first-level
//! names come from the library, which library folders belong to the account, and where the
//! conversations it starts there are recorded. The tree operations that use this are in
//! `view_ops.rs`.

use std::collections::{HashMap, HashSet};
use std::fs::OpenOptions;
use std::io::{self, Write};
use std::os::fd::AsFd;
use std::os::unix::fs::OpenOptionsExt;
use std::path::PathBuf;
use std::sync::Arc;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use cm_conversations::{Hidden, Judge, Origin, Project, Route, Rules, Verdict};
use parking_lot::Mutex;

use super::view_records::LibraryFolder;
use super::{Conversations, FsResult, errno_of};

/// Past this many folders, or records in them, what is known of them is forgotten.
const MAX_PROJECTS: usize = 1 << 16;
const MAX_RECORDS: usize = 1 << 17;
/// How long requests inside a folder rest on the last look at it.
const FRESH_FOR: Duration = Duration::from_millis(100);
/// Hidden folders the log names until the rules change; an account's Linux may make any number.
const MAX_NOTED: usize = 100;

pub(super) struct View {
    pub(super) library: PathBuf,
    settings: Mutex<Settings>,
}

struct Settings {
    rules: Arc<Rules>,
    origin_log: PathBuf,
    account: String,
    /// Bumped by each change of rules, so that a verdict reached under the old ones is not kept.
    generation: u64,
    projects: HashMap<String, Known>,
    /// Records known in all of `projects`.
    records: usize,
    /// The last verdicts under these rules, and when they were reached or confirmed.
    latest: HashMap<String, (Verdict, Instant)>,
    /// The hidden folders the log has named, and why.
    noted: HashSet<(String, Hidden)>,
}

#[derive(Default)]
struct Known {
    /// Judged under its own lock, so that one that takes long holds up only those asking for the
    /// same.
    project: Arc<Mutex<Project>>,
    records: usize,
}

impl Settings {
    /// What is known of `host_name`, making room for it.
    fn known(&mut self, host_name: &str) -> &mut Known {
        if self.projects.len() >= MAX_PROJECTS || self.records >= MAX_RECORDS {
            self.projects.clear();
            self.records = 0;
        }
        self.projects.entry(host_name.to_owned()).or_default()
    }

    fn note_records(&mut self, host_name: &str, project: &Arc<Mutex<Project>>, records: usize) {
        if let Some(known) = self.projects.get_mut(host_name)
            && Arc::ptr_eq(&known.project, project)
        {
            self.records = self.records - known.records + records;
            known.records = records;
        }
    }
}

impl View {
    pub(super) fn new(conversations: &Conversations) -> Self {
        Self {
            library: conversations.library.clone(),
            settings: Mutex::new(Settings {
                rules: Arc::new(conversations.rules.clone()),
                origin_log: conversations.origin_log.clone(),
                account: conversations.account.clone(),
                generation: 0,
                projects: HashMap::new(),
                records: 0,
                latest: HashMap::new(),
                noted: HashSet::new(),
            }),
        }
    }

    /// Takes on everything but the library. Says whether the rules changed.
    pub(super) fn update(&self, conversations: &Conversations) -> bool {
        let mut settings = self.settings.lock();
        settings.origin_log = conversations.origin_log.clone();
        settings.account = conversations.account.clone();
        if *settings.rules == conversations.rules {
            return false;
        }
        settings.rules = Arc::new(conversations.rules.clone());
        settings.generation += 1;
        settings.latest.clear();
        settings.noted.clear();
        true
    }

    fn rules(&self) -> Arc<Rules> {
        self.settings.lock().rules.clone()
    }

    /// The library folder for the first-level name `name`, with the shared folder it would
    /// belong to. Only a name the library folder maps back to counts, so that every library
    /// folder has exactly one name in the view.
    pub(super) fn library_name(&self, name: &str) -> Option<(String, usize)> {
        let rules = self.rules();
        let Route::Library { host_name, folder } = rules.route(name) else {
            return None;
        };
        let is_mutual = rules
            .guest_name(&host_name)
            .is_some_and(|back| back.0 == name && back.1 == folder);
        is_mutual.then_some((host_name, folder))
    }

    /// The first-level name the library folder `host_name` has in the view, if any.
    pub(super) fn guest_name(&self, host_name: &str) -> Option<(String, usize)> {
        let (name, folder) = self.rules().guest_name(host_name)?;
        let found = self.library_name(&name)?;
        (found.0 == host_name && found.1 == folder).then_some((name, folder))
    }

    /// Whether the first-level name `name` is the library's, whether or not the folder exists.
    pub(super) fn routes_to_library(&self, name: &[u8]) -> bool {
        std::str::from_utf8(name).is_ok_and(|name| self.rules().route(name) != Route::Private)
    }

    /// Whether the library folder `host_name`, in `library_root`, holds the conversations of
    /// shared folder `folder`: by all its records, as they are now (see [`Project`]).
    pub(super) fn verdict(
        &self,
        library_root: &impl AsFd,
        host_name: &str,
        folder: usize,
    ) -> FsResult<Verdict> {
        self.verdict_at(library_root, host_name, folder, Instant::now())
    }

    pub(super) fn verdict_at(
        &self,
        library_root: &impl AsFd,
        host_name: &str,
        folder: usize,
        now: Instant,
    ) -> FsResult<Verdict> {
        let (rules, generation, project) = {
            let mut settings = self.settings.lock();
            let project = Arc::clone(&settings.known(host_name).project);
            (settings.rules.clone(), settings.generation, project)
        };
        let source = LibraryFolder::new(library_root, host_name);
        let (verdict, records) = {
            let mut project = project.lock();
            let rules = (&*rules, generation);
            let verdict = project.verdict(&source, rules, (folder, host_name), now);
            (verdict, project.records())
        };
        let verdict = match verdict {
            Ok(verdict) => verdict,
            Err(error) => {
                self.forget(host_name, &error);
                return Err(errno_of(&error));
            }
        };
        if let Verdict::Hidden(why) = verdict
            && self.is_news(host_name, why, generation)
        {
            log_hidden(&rules, host_name, folder, why);
        }
        let mut settings = self.settings.lock();
        settings.note_records(host_name, &project, records);
        if settings.generation == generation {
            if settings.latest.len() >= MAX_PROJECTS {
                settings.latest.clear();
            }
            settings.latest.insert(host_name.to_owned(), (verdict, now));
        }
        Ok(verdict)
    }

    /// After a folder could not be judged: what was known of one that is gone goes too.
    fn forget(&self, host_name: &str, error: &io::Error) {
        let mut settings = self.settings.lock();
        settings.latest.remove(host_name);
        if error.kind() == io::ErrorKind::NotFound
            && let Some(known) = settings.projects.remove(host_name)
        {
            settings.records -= known.records;
        }
    }

    /// Whether `host_name` was found to be shown so recently that requests inside it need no new
    /// look.
    pub(super) fn was_just_shown(&self, host_name: &str) -> bool {
        self.settings
            .lock()
            .latest
            .get(host_name)
            .is_some_and(|(verdict, at)| {
                !matches!(verdict, Verdict::Hidden(_)) && at.elapsed() < FRESH_FOR
            })
    }

    /// Whether `host_name` was last found to be hidden.
    pub(super) fn is_known_hidden(&self, host_name: &str) -> bool {
        matches!(
            self.settings.lock().latest.get(host_name),
            Some((Verdict::Hidden(_), _))
        )
    }

    /// Whether a library folder `host_name` may be made for a project of shared folder `folder`:
    /// anyone who has a project by that code gets what is put in it.
    pub(super) fn may_make(&self, host_name: &str, folder: usize) -> bool {
        let (rules, generation) = {
            let settings = self.settings.lock();
            (settings.rules.clone(), settings.generation)
        };
        let may = Judge::new(&rules).is_told_by_code(folder, host_name);
        if !may && self.is_news(host_name, Hidden::Unproven, generation) {
            log_hidden(&rules, host_name, folder, Hidden::Unproven);
        }
        may
    }

    /// Whether the log has not yet heard, under these rules, that `host_name` is hidden and why.
    fn is_news(&self, host_name: &str, why: Hidden, generation: u64) -> bool {
        let mut settings = self.settings.lock();
        settings.generation == generation
            && settings.noted.len() < MAX_NOTED
            && settings.noted.insert((host_name.to_owned(), why))
    }

    /// Appends one line to the origin log. Failing to record must not fail the guest's create.
    pub(super) fn record_origin(&self, session: &str, project: &str) {
        let (path, account) = {
            let settings = self.settings.lock();
            (settings.origin_log.clone(), settings.account.clone())
        };
        let at = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map_or(0, |since| {
                u64::try_from(since.as_millis()).unwrap_or(u64::MAX)
            });
        let line = Origin {
            session: session.to_owned(),
            project: project.to_owned(),
            account,
            at,
        }
        .line();
        let written = OpenOptions::new()
            .append(true)
            .create(true)
            .mode(0o600)
            .custom_flags(libc::O_NOFOLLOW)
            .open(&path)
            .and_then(|mut log| log.write_all(line.as_bytes()));
        if let Err(error) = written {
            tracing::warn!(%error, "could not record where a conversation started");
        }
    }
}

/// Names the project folder as the part of its name past the shared folder's, so that the rest
/// (which spells the home folder) is cleaned from reports as any path is.
fn log_hidden(rules: &Rules, host_name: &str, folder: usize, why: Hidden) {
    let Some(shared) = rules.folders.get(folder) else {
        return;
    };
    let project = host_name.strip_prefix(&shared.host_key).unwrap_or_default();
    tracing::info!(
        shared_folder = %shared.host_path,
        ?project,
        why = why.as_str(),
        "a project's conversations stay hidden from Linux"
    );
}

#[cfg(test)]
mod tests {
    use cm_conversations::Folder;

    use super::*;

    fn conversations(folders: &[&str]) -> Conversations {
        let folders = folders.iter().map(|path| Folder::new(path, path)).collect();
        Conversations {
            library: "/library".into(),
            rules: Rules::new(folders),
            origin_log: "/origins".into(),
            account: "a-1".into(),
        }
    }

    #[test]
    fn the_log_hears_once_of_each_hidden_folder_and_reason_until_the_rules_change() {
        let view = View::new(&conversations(&["/x/app"]));
        assert!(view.is_news("-x-app-old", Hidden::Unresolved, 0));
        assert!(!view.is_news("-x-app-old", Hidden::Unresolved, 0));
        assert!(view.is_news("-x-app-old", Hidden::Outside, 0));
        assert!(view.is_news("-x-app-new", Hidden::Outside, 0));
        assert!(!view.update(&conversations(&["/x/app"])));
        assert!(!view.is_news("-x-app-new", Hidden::Outside, 0));
        assert!(view.update(&conversations(&["/x/app", "/y"])));
        assert!(
            !view.is_news("-x-app-new", Hidden::Outside, 0),
            "judged by old rules"
        );
        assert!(view.is_news("-x-app-new", Hidden::Outside, 1));
    }

    #[test]
    fn the_log_hears_of_no_more_folders_than_it_may() {
        let view = View::new(&conversations(&["/x/app"]));
        let heard = (0..MAX_NOTED * 2)
            .filter(|index| view.is_news(&format!("-x-app-{index}"), Hidden::Outside, 0))
            .count();
        assert_eq!(heard, MAX_NOTED);
    }

    #[test]
    fn a_folder_that_takes_long_to_judge_holds_up_no_other() {
        let guard = tempfile::tempdir().expect("temporary folder");
        let base = std::fs::canonicalize(guard.path()).expect("canonical path");
        std::fs::create_dir(base.join("-x-app-quick")).expect("mkdir");
        let library = std::fs::File::open(&base).expect("open");
        let view = View::new(&conversations(&["/x/app"]));
        let slow = Arc::clone(&view.settings.lock().known("-x-app-slow").project);
        let judging = slow.lock();
        let (sender, answers) = std::sync::mpsc::channel();
        std::thread::scope(|scope| {
            scope.spawn(|| {
                let _ = sender.send(view.verdict(&library, "-x-app-quick", 0));
            });
            let answer = answers.recv_timeout(Duration::from_secs(10));
            drop(judging);
            assert_eq!(answer, Ok(Ok(Verdict::Hidden(Hidden::Unproven))));
        });
    }

    #[test]
    fn no_more_records_are_kept_than_may_be() {
        let view = View::new(&conversations(&["/x/app"]));
        let mut settings = view.settings.lock();
        for index in 0..64 {
            let name = format!("-x-app-{index}");
            let project = Arc::clone(&settings.known(&name).project);
            settings.note_records(&name, &project, MAX_RECORDS / 8);
            settings.note_records(&name, &project, MAX_RECORDS / 4);
            assert!(settings.records <= MAX_RECORDS);
            assert!(settings.projects.len() <= 4);
        }
    }
}
