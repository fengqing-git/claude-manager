//! An account's conversation view (`docs/conversation-sync.md`): one share whose first-level
//! project folders live either in the account's own folder or in this computer's conversation
//! library, where the account may not delete conversation records.
mod records;

use self::records::LibraryFolder;
use super::codec::Attrs;
use super::hidden::{Visibility, locations};
use super::operations::{attributes, entries};
use super::platform::Directory;
use super::roots::{self, Location};
use cm_conversations::{
    Hidden, Judge, Origin, Project, Route, Rules, Verdict, is_protected, session_of,
};
use std::collections::{BTreeMap, HashMap, HashSet};
use std::ffi::OsStr;
use std::io::{self, Seek, SeekFrom, Write};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, PoisonError};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

/// Past this many folders, or records in them, what is known of them is forgotten.
const MAX_PROJECTS: usize = 4096;
const MAX_RECORDS: usize = 1 << 17;
/// How long requests on an open handle rest on the last look at its project folder.
const FRESH_FOR: Duration = Duration::from_millis(100);
/// Hidden folders the log names; an account's Linux may make any number.
const MAX_NOTED: usize = 100;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ConversationView {
    /// This computer's Claude Code `projects` folder.
    pub library: PathBuf,
    pub rules: Rules,
    /// Where each conversation the account starts in the library is recorded.
    pub origin_log: PathBuf,
    pub account: String,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) enum Side {
    /// An ordinary share.
    Share,
    /// The top level of a view, where both kinds of project folders meet.
    ViewTop,
    /// At or below a project folder of the account's own.
    Private,
    /// At or below the library's project folder `project`.
    Library { project: String, folder: usize },
}

pub(super) struct Place {
    pub directory: Directory,
    pub name: String,
    pub side: Side,
}

enum Presence {
    Missing,
    /// The library has it, and whose it is.
    There(Verdict),
    Foreign,
}

pub(super) struct View {
    settings: ConversationView,
    /// The library is a disk location or lies inside one: it counts as missing.
    is_library_hidden: bool,
    projects: Mutex<HashMap<(usize, String), Known>>,
    /// The hidden folders the log has named, and why.
    noted: Mutex<HashSet<(String, Hidden)>>,
}

#[derive(Clone, Default)]
struct Known {
    /// Under its own lock, so that one that takes long holds up only those asking for the same.
    project: Arc<Mutex<Project>>,
    /// How many records it keeps in memory.
    records: usize,
    /// The last verdict, and when it was reached or confirmed.
    latest: Option<(Verdict, Instant)>,
}

impl View {
    pub fn new(settings: ConversationView) -> Self {
        Self {
            is_library_hidden: locations::holds(&settings.library),
            settings,
            projects: Mutex::new(HashMap::new()),
            noted: Mutex::new(HashSet::new()),
        }
    }

    fn library(&self) -> io::Result<Directory> {
        if self.is_library_hidden {
            return Err(roots::not_found());
        }
        Directory::root(&self.settings.library)
    }

    /// Whether the rules still send `guest_name` to the library's `host_name`, and that is not
    /// someone else's. Looks at the folder again at most every moment.
    pub fn still_shows(&self, guest_name: &str, host_name: &str) -> bool {
        let Route::Library {
            host_name: name,
            folder,
        } = self.settings.rules.route(guest_name)
        else {
            return false;
        };
        if name != host_name {
            return false;
        }
        let known = self.known(&(folder, name));
        if let Some((verdict, at)) = known.latest
            && at.elapsed() < FRESH_FOR
        {
            return !matches!(verdict, Verdict::Hidden(_));
        }
        let presence = self
            .library()
            .and_then(|library| self.presence(&library, host_name, folder));
        match presence {
            Ok(Presence::There(verdict)) => !matches!(verdict, Verdict::Hidden(_)),
            // A folder removed on this computer answers for itself.
            Ok(Presence::Missing) => true,
            Ok(Presence::Foreign) | Err(_) => false,
        }
    }

    /// Whether a library folder `host_name` may be made for a project of shared folder `folder`:
    /// anyone who has a project by that code gets what is put in it.
    pub fn may_make(&self, host_name: &str, folder: usize) -> bool {
        let may = Judge::new(&self.settings.rules).is_told_by_code(folder, host_name);
        if !may {
            self.note_hidden(host_name, folder, Hidden::Unproven);
        }
        may
    }

    /// Where the first-level name `name` lives; `private` is the account's own folder.
    pub fn resolve(&self, private: Directory, name: &str) -> io::Result<Place> {
        let place = self.library_place(&private, name)?;
        Ok(place.unwrap_or_else(|| Place::private(private, name)))
    }

    /// Where a folder made under the first-level name `name` goes: to the library only as
    /// [`View::may_make`] says.
    pub fn resolve_new(&self, private: Directory, name: &str) -> io::Result<Place> {
        let place = self.library_place(&private, name)?.filter(|place| {
            let Side::Library { project, folder } = &place.side else {
                return true;
            };
            exists(&place.directory, project) || self.may_make(project, *folder)
        });
        Ok(place.unwrap_or_else(|| Place::private(private, name)))
    }

    fn library_place(&self, private: &Directory, name: &str) -> io::Result<Option<Place>> {
        let Route::Library { host_name, folder } = self.settings.rules.route(name) else {
            return Ok(None);
        };
        let library = self.library()?;
        let is_library = match self.presence(&library, &host_name, folder)? {
            Presence::There(verdict) => verdict.is_shown(|| exists(private, name)),
            Presence::Foreign => false,
            // A new project folder goes to the library unless the account has its own already.
            Presence::Missing => !exists(private, name),
        };
        Ok(is_library.then(|| Place {
            directory: library,
            name: host_name.clone(),
            side: Side::Library {
                project: host_name,
                folder,
            },
        }))
    }

    /// The account's own project folders and the library's that belong, the library's winning
    /// a name both have.
    pub fn list(
        &self,
        private: &Directory,
        visibility: Option<&Visibility>,
    ) -> io::Result<Vec<(String, Attrs)>> {
        let mut merged: BTreeMap<String, Attrs> =
            entries(private, visibility)?.into_iter().collect();
        match self.library().and_then(|library| {
            let names = library.names()?;
            Ok((library, names))
        }) {
            Ok((library, names)) => {
                for host_name in names {
                    let Ok(host_name) = host_name.into_string() else {
                        continue;
                    };
                    let own = |name: &str| exists(private, name);
                    if let Some((guest_name, attrs)) = self.shown(&library, &host_name, own) {
                        merged.insert(guest_name, attrs);
                    }
                }
            }
            Err(error) => tracing::warn!(
                kind = ?error.kind(),
                "conversation library is unavailable; listing the account's own projects only"
            ),
        }
        Ok(merged.into_iter().collect())
    }

    /// The guest name and attributes of a library project folder the account may see, which may
    /// have a folder of its own by that name.
    fn shown(
        &self,
        library: &Directory,
        host_name: &str,
        has_own: impl FnOnce(&str) -> bool,
    ) -> Option<(String, Attrs)> {
        let (guest_name, folder) = self.settings.rules.guest_name(host_name)?;
        let route = Route::Library {
            host_name: host_name.to_owned(),
            folder,
        };
        if self.settings.rules.route(&guest_name) != route {
            return None;
        }
        let Ok(Presence::There(verdict)) = self.presence(library, host_name, folder) else {
            return None;
        };
        if !verdict.is_shown(|| has_own(&guest_name)) {
            return None;
        }
        let attrs = attributes(&library.metadata(OsStr::new(host_name)).ok()?);
        Some((guest_name, attrs))
    }

    /// Project codes collide (`/a/b-c` and `/a/b/c`), so a library folder is shown only when its
    /// conversations say they started inside the shared folder, or before they do, when its code
    /// can be of nothing else.
    fn presence(
        &self,
        library: &Directory,
        host_name: &str,
        folder: usize,
    ) -> io::Result<Presence> {
        let key = (folder, host_name.to_owned());
        let project = match library.child(OsStr::new(host_name)) {
            Ok(project) => project,
            Err(error) if error.kind() == io::ErrorKind::NotFound => {
                self.projects().remove(&key);
                return Ok(Presence::Missing);
            }
            Err(_) if is_not_plain_directory(library, host_name) => {
                return Ok(Presence::Foreign);
            }
            Err(error) => return Err(error),
        };
        let known = self.known(&key);
        let now = Instant::now();
        let (verdict, records) = {
            let mut judged = known.project.lock().unwrap_or_else(PoisonError::into_inner);
            let source = LibraryFolder(&project);
            let rules = (&self.settings.rules, 0);
            let verdict = judged.verdict(&source, rules, (folder, host_name), now)?;
            (verdict, judged.records())
        };
        if let Verdict::Hidden(why) = verdict {
            self.note_hidden(host_name, folder, why);
        }
        if let Some(known) = self.projects().get_mut(&key) {
            known.latest = Some((verdict, now));
            known.records = records;
        }
        Ok(Presence::There(verdict))
    }

    fn known(&self, key: &(usize, String)) -> Known {
        let mut projects = self.projects();
        if !projects.contains_key(key) {
            let records: usize = projects.values().map(|known| known.records).sum();
            if projects.len() >= MAX_PROJECTS || records >= MAX_RECORDS {
                projects.clear();
            }
        }
        projects.entry(key.clone()).or_default().clone()
    }

    fn projects(&self) -> std::sync::MutexGuard<'_, HashMap<(usize, String), Known>> {
        self.projects.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Names the project folder as the part of its name past the shared folder's, so that the
    /// rest (which spells the home folder) is cleaned from reports as any path is.
    fn note_hidden(&self, host_name: &str, folder: usize, why: Hidden) {
        let Some(shared) = self.settings.rules.folders.get(folder) else {
            return;
        };
        let mut noted = self.noted.lock().unwrap_or_else(PoisonError::into_inner);
        if noted.len() >= MAX_NOTED || !noted.insert((host_name.to_owned(), why)) {
            return;
        }
        let project = host_name.strip_prefix(&shared.host_key).unwrap_or_default();
        tracing::info!(
            shared_folder = %shared.host_path,
            ?project,
            why = why.as_str(),
            "a project's conversations stay hidden from Linux"
        );
    }

    /// Appends where a conversation started; never fails the request that created it.
    pub fn record_origin(&self, project: &str, session: &str) {
        let origin = Origin {
            session: session.to_owned(),
            project: project.to_owned(),
            account: self.settings.account.clone(),
            at: SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .map_or(0, |time| {
                    u64::try_from(time.as_millis()).unwrap_or(u64::MAX)
                }),
        };
        if let Err(error) = append(&self.settings.origin_log, origin.line().as_bytes()) {
            tracing::warn!(
                kind = ?error.kind(),
                "could not record where a conversation started"
            );
        }
    }
}

impl Place {
    fn private(directory: Directory, name: &str) -> Self {
        Self {
            directory,
            name: name.to_owned(),
            side: Side::Private,
        }
    }
}

impl Location {
    fn is_library(&self) -> bool {
        matches!(self.side, Side::Library { .. })
    }

    fn is_protected(&self) -> bool {
        self.is_library() && self.name.as_deref().is_some_and(is_protected)
    }

    /// The guest and library names of the project folder a handle here depends on.
    pub fn project(&self) -> Option<(String, String)> {
        match &self.side {
            Side::Library { project, .. } => {
                Some((self.relative.first()?.clone(), project.clone()))
            }
            _ => None,
        }
    }

    /// The library's project folders and conversation records are everyone's.
    pub fn check_remove(&self) -> io::Result<()> {
        if self.is_library() && (self.relative.len() == 1 || self.is_protected()) {
            return Err(roots::denied());
        }
        Ok(())
    }

    /// The library's top level holds only project folders, made with mkdir.
    pub fn check_open(&self) -> io::Result<()> {
        if self.is_library() && self.relative.len() == 1 {
            return Err(roots::denied());
        }
        Ok(())
    }

    /// Links the guest plants in the library would be followed by this computer's tools.
    pub fn check_link(&self) -> io::Result<()> {
        if self.is_library() {
            return Err(roots::denied());
        }
        Ok(())
    }

    /// The library project and session id when opening with `flags` creates a conversation's
    /// main record there.
    pub fn new_session(&self, flags: u32) -> Option<(String, String)> {
        let Side::Library { project, .. } = &self.side else {
            return None;
        };
        let name = self.name.as_deref()?;
        let session = session_of(name)?;
        let is_new = flags & 8 != 0
            && self.relative.len() == 2
            && matches!(
                self.directory.link(OsStr::new(name)),
                Err(error) if error.kind() == io::ErrorKind::NotFound
            );
        is_new.then(|| (project.clone(), session.to_owned()))
    }
}

/// Renames stay inside one of the two folders a view is made of, leave the library's project
/// folders where they are, and never move or replace a conversation record there.
pub(super) fn check_rename(old: &Location, new: &Location) -> io::Result<()> {
    if old.is_library() != new.is_library()
        || old.is_library() && (old.relative.len() == 1 || new.relative.len() == 1)
        || old.is_protected()
        || new.is_protected()
    {
        return Err(roots::denied());
    }
    Ok(())
}

fn exists(directory: &Directory, name: &str) -> bool {
    directory.link(OsStr::new(name)).is_ok()
}

fn is_not_plain_directory(directory: &Directory, name: &str) -> bool {
    let name = OsStr::new(name);
    directory.link(name).unwrap_or(false)
        || directory
            .metadata(name)
            .is_ok_and(|metadata| !metadata.is_dir())
}

fn append(path: &Path, line: &[u8]) -> io::Result<()> {
    let (Some(parent), Some(name)) = (path.parent(), path.file_name()) else {
        return Err(roots::invalid());
    };
    let mut file = Directory::root(parent)?.open(name, 2 | 4 | 8)?;
    file.seek(SeekFrom::End(0))?;
    file.write_all(line)
}

#[cfg(test)]
mod tests;
