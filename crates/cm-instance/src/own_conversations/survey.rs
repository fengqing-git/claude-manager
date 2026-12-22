//! Which of an account's own project folders have something for the library's. Blocking.

use std::collections::{BTreeSet, HashMap};
use std::io::{self, Seek as _, SeekFrom};
use std::time::Instant;

use cm_conversations::{
    Judge, Route, Rules, Source as _, Stamp, Verdict, is_protected, transcript_cwd,
};

use super::conversation_of;
use super::folder::{Folder, Kind};
use crate::conversation_status::ConversationLayout;

const MAX_DEPTH: usize = 8;
const MAX_FILES: usize = 200_000;
const MAX_RECORDS: usize = 1 << 14;
/// Read of a record to find where its conversation started, and of one that begins with a
/// pasted picture.
const HEAD: u64 = 64 << 10;
const LONG_HEAD: u64 = 16 << 20;

/// A project folder of the account's own that has something for the library's.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct Project {
    /// What Linux calls it, and the account's own folder.
    pub(super) name: String,
    /// What the library calls it.
    pub(super) host_name: String,
    /// The view still shows the account's own, so that Linux goes on writing there until it is
    /// put away.
    pub(super) is_shown: bool,
    /// All it holds may go to the library, not only `conversations`.
    pub(super) is_whole: bool,
    /// Those that may go there, by the names of their records.
    pub(super) conversations: BTreeSet<String>,
}

#[derive(Debug, Default)]
pub(super) struct Survey {
    pub(super) projects: Vec<Project>,
    /// Own folders that could not be looked into.
    pub(super) unread: u64,
}

impl Survey {
    pub(super) fn is_empty(&self) -> bool {
        self.projects.is_empty() && self.unread == 0
    }
}

/// The account's own project folders that the library's take the place of in the view, as far as
/// what they hold is the library's to have. With `may_make`, also those the library has none of
/// yet and the view would make there.
pub(super) fn survey(layout: &ConversationLayout, may_make: bool) -> io::Result<Survey> {
    let mut survey = Survey::default();
    let sides = (
        Folder::open(&layout.private)?,
        Folder::open(&layout.library)?,
    );
    let (Some(private), Some(library)) = sides else {
        return Ok(survey);
    };
    for name in private.list()?.names {
        let Route::Library { host_name, folder } = layout.rules.route(&name) else {
            continue;
        };
        // The view leads there only when the way back is the same.
        if layout.rules.shown_name(&host_name) != Some((name.clone(), folder)) {
            continue;
        }
        let names = (name, host_name);
        match look(&private, &library, names, (&layout.rules, folder), may_make) {
            Ok(project) => survey.projects.extend(project),
            Err(error) => {
                tracing::debug!(%error, "cannot look into a project folder of an account's own");
                survey.unread += 1;
            }
        }
    }
    Ok(survey)
}

fn look(
    private: &Folder,
    library: &Folder,
    (name, host_name): (String, String),
    (rules, folder): (&Rules, usize),
    may_make: bool,
) -> io::Result<Option<Project>> {
    // A link by either name is no folder of the view's.
    let is_folder = |side: &Folder, name: &str| -> io::Result<Option<bool>> {
        Ok(side.entry(name)?.map(|entry| entry.kind == Kind::Folder))
    };
    if is_folder(private, &name)? != Some(true) {
        return Ok(None);
    }
    match is_folder(library, &host_name)? {
        Some(true) => {}
        None if may_make => {}
        _ => return Ok(None),
    }
    let (Some(own), there) = (private.child(&name)?, library.child(&host_name)?) else {
        return Ok(None);
    };
    let verdict = match &there {
        Some(there) => Some(verdict(there, rules, (folder, &host_name))?),
        None => None,
    };
    if matches!(verdict, Some(Verdict::Hidden(_))) {
        return Ok(None);
    }
    let started = Started::read(&own, rules, folder)?;
    let judge = Judge::new(rules);
    let is_told = || judge.is_told_by_code(folder, &host_name);
    let has_inside = !started.inside.is_empty();
    if verdict.is_none() && !(has_inside && is_told()) {
        return Ok(None);
    }
    // One conversation from elsewhere would hide the library's folder from every account.
    let is_whole = !started.is_outside && ((has_inside && !started.is_unsaid) || is_told());
    let is_shown = verdict != Some(Verdict::Inside);
    // Of a folder the view shows, a part is not taken out: the rest would go out of sight.
    if !is_whole && (is_shown || !has_inside) {
        return Ok(None);
    }
    let mut conversations = started.inside;
    if is_whole {
        conversations.extend(started.silent);
    }
    Ok(Some(Project {
        name,
        host_name,
        is_shown,
        is_whole,
        conversations,
    }))
}

fn verdict(
    library: &Folder,
    rules: &Rules,
    (folder, host_name): (usize, &str),
) -> io::Result<Verdict> {
    let mut project = cm_conversations::Project::default();
    project.verdict(library, (rules, 0), (folder, host_name), Instant::now())
}

/// Whether the library's folder of `project` is still the account's to see.
pub(super) fn is_in_sight(library: &Folder, rules: &Rules, project: &Project) -> io::Result<bool> {
    let Route::Library { folder, .. } = rules.route(&project.name) else {
        return Ok(false);
    };
    let verdict = verdict(library, rules, (folder, &project.host_name))?;
    Ok(!matches!(verdict, Verdict::Hidden(_)))
}

/// Takes in the conversations that began in `own`, the whole folder of `project`, since it was
/// looked into; whether all of them belong there.
pub(super) fn take_in(own: &Folder, rules: &Rules, project: &mut Project) -> io::Result<bool> {
    let Route::Library { folder, .. } = rules.route(&project.name) else {
        return Ok(false);
    };
    let started = Started::read(own, rules, folder)?;
    project.conversations.extend(started.inside);
    project.conversations.extend(started.silent);
    Ok(!started.is_outside)
}

/// How the project folders both sides have by one name were when they were last compared, the
/// account's own first.
pub(super) type Known = HashMap<String, (Stamp, Stamp)>;

/// Whether there is a project folder both sides have that is not as `known`, which takes over
/// how it is now. Cheap: only the folders themselves are looked at.
pub(super) fn has_changed(layout: &ConversationLayout, known: &mut Known) -> bool {
    let now = both(layout).unwrap_or_default();
    let is_new = now.iter().any(|(name, how)| known.get(name) != Some(how));
    *known = now;
    is_new
}

fn both(layout: &ConversationLayout) -> io::Result<Known> {
    let mut both = Known::new();
    let sides = (
        Folder::open(&layout.private)?,
        Folder::open(&layout.library)?,
    );
    let (Some(private), Some(library)) = sides else {
        return Ok(both);
    };
    for name in private.list()?.names {
        let Route::Library { host_name, .. } = layout.rules.route(&name) else {
            continue;
        };
        if let (Some(own), Some(there)) = (private.entry(&name)?, library.entry(&host_name)?) {
            both.insert(name, (own.stamp, there.stamp));
        }
    }
    Ok(both)
}

/// Where the conversations of one of the account's own project folders started, each by the name
/// of its record.
#[derive(Debug, Default)]
struct Started {
    /// In the shared folder.
    inside: BTreeSet<String>,
    /// They do not say.
    silent: BTreeSet<String>,
    /// One started elsewhere.
    is_outside: bool,
    /// One of the silent ones was not read to its end.
    is_unsaid: bool,
}

impl Started {
    fn read(own: &Folder, rules: &Rules, folder: usize) -> io::Result<Self> {
        let Some(records) = own.records(MAX_RECORDS)? else {
            return Err(io::Error::other("too many conversations in one project"));
        };
        let mut started = Self::default();
        for (name, _) in records {
            let conversation = conversation_of(&name).to_owned();
            let (mut file, stamp) = match own.open(&name) {
                Ok(Some(opened)) => opened,
                Ok(None) => continue,
                Err(error) if error.kind() == io::ErrorKind::PermissionDenied => {
                    started.silent.insert(conversation);
                    started.is_unsaid = true;
                    continue;
                }
                Err(error) => return Err(error),
            };
            let mut cwd = transcript_cwd(&file, HEAD);
            if cwd.is_none() && stamp.length > HEAD {
                file.seek(SeekFrom::Start(0))?;
                cwd = transcript_cwd(&file, LONG_HEAD);
            }
            match cwd {
                Some(cwd) if rules.belongs(folder, &cwd) => {
                    started.inside.insert(conversation);
                }
                Some(_) => started.is_outside = true,
                None => {
                    started.silent.insert(conversation);
                    started.is_unsaid |= stamp.length > LONG_HEAD;
                }
            }
        }
        Ok(started)
    }
}

#[derive(Debug, Clone)]
pub(super) struct Found {
    /// Its names below the project folder; never empty.
    pub(super) path: Vec<String>,
    pub(super) stamp: Stamp,
}

impl Found {
    pub(super) fn conversation(&self) -> &str {
        self.path.first().map_or("", |name| conversation_of(name))
    }

    /// The record of a whole conversation, not of one of its agents.
    pub(super) fn is_conversation(&self) -> bool {
        matches!(self.path.as_slice(), [name] if is_protected(name))
    }

    /// Whether Claude Code only ever adds to it, so that a copy made while it writes is the
    /// beginning of what it will be.
    pub(super) fn is_only_added_to(&self) -> bool {
        let is_output = self.path.get(1).is_some_and(|name| name == "tool-results");
        is_output || self.path.last().is_some_and(|name| is_protected(name))
    }

    /// Changes with whatever is written to it.
    pub(super) fn state(&self) -> (u64, i128) {
        (self.stamp.length, self.stamp.modified)
    }
}

/// What of a project folder goes to the library.
#[derive(Debug, Default)]
pub(super) struct Files {
    pub(super) found: Vec<Found>,
    /// There is more to go.
    pub(super) is_cut: bool,
    /// There is a conversation that began since the folder was looked into. Where it started is
    /// not known.
    pub(super) has_new: bool,
}

/// The plain files of a project folder that go to the library.
pub(super) fn files(own: &Folder, project: &Project) -> io::Result<Files> {
    let mut files = Files::default();
    let mut waiting = vec![Vec::new()];
    while let Some(parts) = waiting.pop() {
        let Some(folder) = own.below(&parts, false)? else {
            continue;
        };
        let listing = folder.list()?;
        files.is_cut |= listing.is_cut;
        for name in listing.names {
            let is_known =
                !parts.is_empty() || project.conversations.contains(conversation_of(&name));
            if !is_known && !project.is_whole {
                continue;
            }
            let Some(entry) = folder.entry(&name)? else {
                continue;
            };
            if !is_known && is_protected(&name) && entry.kind == Kind::File {
                files.has_new = true;
                continue;
            }
            if files.found.len() >= MAX_FILES {
                files.is_cut = true;
                return Ok(files);
            }
            let path = [parts.as_slice(), &[name]].concat();
            match entry.kind {
                Kind::File => files.found.push(Found {
                    path,
                    stamp: entry.stamp,
                }),
                Kind::Folder if path.len() < MAX_DEPTH => waiting.push(path),
                Kind::Folder => files.is_cut = true,
                Kind::Other => {}
            }
        }
    }
    Ok(files)
}
