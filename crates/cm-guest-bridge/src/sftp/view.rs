//! An account's conversation view (`docs/conversation-sync.md`): one share whose first-level
//! project folders live either in the account's own folder or in this computer's conversation
//! library, where the account may not delete conversation records.
use super::codec::Attrs;
use super::hidden::Visibility;
use super::operations::{attributes, entries};
use super::platform::Directory;
use super::roots::{self, Location};
use cm_conversations::{Origin, Route, Rules, is_protected, session_of, transcript_cwd};
use std::collections::{BTreeMap, HashMap};
use std::ffi::OsStr;
use std::io::{self, Seek, SeekFrom, Write};
use std::path::{Path, PathBuf};
use std::sync::{Mutex, PoisonError};
use std::time::{SystemTime, UNIX_EPOCH};

/// Conversations read to decide whether a library project folder belongs to a shared folder.
const SAMPLED: usize = 3;
/// Entries tried for those samples, so odd entries named `*.jsonl` cannot make it unbounded.
const ATTEMPTS: usize = 16;
const SAMPLE_BYTES: u64 = 64 * 1024;
const VERDICTS: usize = 4096;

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
    Belongs,
    Foreign,
}

pub(super) struct View {
    settings: ConversationView,
    verdicts: Mutex<HashMap<(usize, String), bool>>,
}

impl View {
    pub fn new(settings: ConversationView) -> Self {
        Self {
            settings,
            verdicts: Mutex::new(HashMap::new()),
        }
    }

    /// Whether the rules still send `guest_name` to the library's `host_name`.
    pub fn routes_to_library(&self, guest_name: &str, host_name: &str) -> bool {
        matches!(
            self.settings.rules.route(guest_name),
            Route::Library { host_name: name, .. } if name == host_name
        )
    }

    /// Where the first-level name `name` lives; `private` is the account's own folder.
    pub fn resolve(&self, private: Directory, name: &str) -> io::Result<Place> {
        let Route::Library { host_name, folder } = self.settings.rules.route(name) else {
            return Ok(Place::private(private, name));
        };
        let library = Directory::root(&self.settings.library)?;
        let is_library = match self.presence(&library, &host_name, folder)? {
            Presence::Belongs => true,
            Presence::Foreign => false,
            // A new project folder goes to the library unless the account has its own already.
            Presence::Missing => !exists(&private, name),
        };
        if !is_library {
            return Ok(Place::private(private, name));
        }
        Ok(Place {
            directory: library,
            name: host_name.clone(),
            side: Side::Library {
                project: host_name,
                folder,
            },
        })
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
        match Directory::root(&self.settings.library).and_then(|library| {
            let names = library.names()?;
            Ok((library, names))
        }) {
            Ok((library, names)) => {
                for host_name in names {
                    let Ok(host_name) = host_name.into_string() else {
                        continue;
                    };
                    if let Some((guest_name, attrs)) = self.shown(&library, &host_name) {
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

    /// The guest name and attributes of a library project folder the account may see.
    fn shown(&self, library: &Directory, host_name: &str) -> Option<(String, Attrs)> {
        let (guest_name, folder) = self.settings.rules.guest_name(host_name)?;
        let route = Route::Library {
            host_name: host_name.to_owned(),
            folder,
        };
        if self.settings.rules.route(&guest_name) != route
            || !matches!(
                self.presence(library, host_name, folder),
                Ok(Presence::Belongs)
            )
        {
            return None;
        }
        let attrs = attributes(&library.metadata(OsStr::new(host_name)).ok()?);
        Some((guest_name, attrs))
    }

    /// Project codes collide (`/a/b-c` and `/a/b/c`), so a library folder is shown only when its
    /// conversations say they started inside the shared folder.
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
                self.verdicts().remove(&key);
                return Ok(Presence::Missing);
            }
            Err(_) if is_not_plain_directory(library, host_name) => {
                return Ok(Presence::Foreign);
            }
            Err(error) => return Err(error),
        };
        if let Some(&belongs) = self.verdicts().get(&key) {
            return Ok(Presence::from(belongs));
        }
        match self.judge(&project, folder)? {
            Some(belongs) => {
                self.remember(key, belongs);
                Ok(Presence::from(belongs))
            }
            // Not cached: a conversation may still arrive that says otherwise.
            None => Ok(Presence::Belongs),
        }
    }

    /// Whether the sampled conversations all started inside the folder; `None` without any.
    fn judge(&self, project: &Directory, folder: usize) -> io::Result<Option<bool>> {
        let mut names: Vec<String> = project
            .names()?
            .into_iter()
            .filter_map(|name| name.into_string().ok())
            .filter(|name| is_protected(name))
            .collect();
        names.sort_unstable();
        let mut verdict = None;
        let mut sampled = 0;
        for name in names.iter().take(ATTEMPTS) {
            // Directories and links named like records are not records.
            let Ok(file) = project.open(OsStr::new(name), 1) else {
                continue;
            };
            if let Some(cwd) = transcript_cwd(file, SAMPLE_BYTES) {
                if !self.settings.rules.belongs(folder, &cwd) {
                    return Ok(Some(false));
                }
                verdict = Some(true);
            }
            sampled += 1;
            if sampled == SAMPLED {
                break;
            }
        }
        Ok(verdict)
    }

    fn verdicts(&self) -> std::sync::MutexGuard<'_, HashMap<(usize, String), bool>> {
        self.verdicts.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn remember(&self, key: (usize, String), belongs: bool) {
        let mut verdicts = self.verdicts();
        if verdicts.len() >= VERDICTS {
            verdicts.clear();
        }
        verdicts.insert(key, belongs);
    }

    /// The account just created this library project folder, so it is the account's.
    pub fn created(&self, location: &Location) {
        if let Side::Library { project, folder } = &location.side
            && location.relative.len() == 1
        {
            self.remember((*folder, project.clone()), true);
        }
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

impl Presence {
    fn from(belongs: bool) -> Self {
        if belongs {
            Self::Belongs
        } else {
            Self::Foreign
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
