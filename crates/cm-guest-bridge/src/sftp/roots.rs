use super::hidden::{Hidden, Rules, Tracker, Visibility, locations};
use super::platform::{self, Directory};
use super::view::{ConversationView, Place, Side, View};
use std::collections::BTreeMap;
use std::ffi::OsStr;
use std::io;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, PoisonError, RwLock};

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SharedDirectory {
    pub key: String,
    pub path: PathBuf,
    pub read_only: bool,
    /// Serve the share as an account's conversation view (`docs/conversation-sync.md`).
    pub conversations: Option<ConversationView>,
}
impl SharedDirectory {
    /// Same directories with the same access: open handles may survive a change of the rest.
    fn is_same_place(&self, other: &Self) -> bool {
        self.key == other.key
            && self.path == other.path
            && self.read_only == other.read_only
            && self.conversations.as_ref().map(|view| &view.library)
                == other.conversations.as_ref().map(|view| &view.library)
    }
}
#[derive(Clone)]
pub(super) struct Root {
    pub spec: Arc<SharedDirectory>,
    pub identity: (u64, u64),
    /// Handles opened under another generation of this root are revoked.
    pub generation: u64,
    pub view: Option<Arc<View>>,
    /// The hidden folders inside this share; `None` for the many shares without any.
    pub rules: Option<Arc<Rules>>,
    /// The share is a disk location or lies inside one.
    pub is_disk_location: bool,
}
impl Root {
    fn new(spec: SharedDirectory, identity: (u64, u64), generation: u64) -> Self {
        let view = spec
            .conversations
            .clone()
            .map(|view| Arc::new(View::new(view)));
        Self {
            is_disk_location: locations::holds(&spec.path),
            spec: Arc::new(spec),
            identity,
            generation,
            view,
            rules: None,
        }
    }
}
#[derive(Default)]
struct State {
    /// Revokes listings of the share root table itself.
    generation: u64,
    roots: BTreeMap<String, Root>,
    /// None of them is served yet ([`SharedRoots::closed`]).
    is_closed: bool,
}
pub struct SharedRoots {
    state: RwLock<State>,
    /// Serializes changes.
    update: Mutex<()>,
    hidden: Hidden,
}
impl Default for SharedRoots {
    fn default() -> Self {
        Self::with_hidden(Vec::new())
    }
}
impl SharedRoots {
    /// A share containing one of `hidden` (absolute canonical host paths) serves that folder as
    /// if it did not exist (`hidden.rs`); shares inside one are served as usual, but nothing is
    /// shown of a disk location (`hidden/locations.rs`).
    pub fn with_hidden(hidden: Vec<PathBuf>) -> Self {
        Self::hiding(Hidden::new(hidden))
    }
    pub(super) fn hiding(hidden: Hidden) -> Self {
        Self {
            state: RwLock::new(State::default()),
            update: Mutex::new(()),
            hidden,
        }
    }
    /// Blocks while opening the shares, and for no more than a moment on a disk location that
    /// does not answer.
    pub fn replace(&self, shares: Vec<SharedDirectory>) -> io::Result<()> {
        if shares.len() > 64 {
            return Err(invalid());
        }
        let _update = self.update.lock().unwrap_or_else(PoisonError::into_inner);
        let mut requested = BTreeMap::new();
        for share in &shares {
            if !is_valid_key(&share.key) || requested.insert(share.key.clone(), share).is_some() {
                return Err(invalid());
            }
        }
        {
            let mut state = self.state.write().unwrap_or_else(PoisonError::into_inner);
            let before = state.roots.len();
            state.roots.retain(|key, root| {
                requested
                    .get(key)
                    .is_some_and(|share| root.spec.is_same_place(share))
            });
            if before != state.roots.len() {
                state.generation = state.generation.checked_add(1).ok_or_else(invalid)?;
            }
            // Conversation rules change whenever a folder is shared or unshared: take them at
            // once, before opening anything, and keep the share's open handles.
            for (key, root) in &mut state.roots {
                if let Some(&share) = requested.get(key)
                    && *root.spec != *share
                {
                    let rules = root.rules.take();
                    *root = Root::new(share.clone(), root.identity, root.generation);
                    root.rules = rules;
                }
            }
        }
        let survey = self.hidden.survey(shares.iter().flat_map(|share| {
            let library = share.conversations.as_ref().map(|view| &view.library);
            std::iter::once(&share.path)
                .chain(library)
                .map(PathBuf::as_path)
        }));
        let mut opened = BTreeMap::new();
        for share in shares {
            let identity = platform::identity(Directory::root(&share.path)?.file())?;
            let rules = survey.rules(&share.path, identity);
            opened.insert(share.key.clone(), (share, identity, rules));
        }
        let mut state = self.state.write().unwrap_or_else(PoisonError::into_inner);
        if state.roots.len() == opened.len()
            && state.roots.iter().all(|(key, root)| {
                opened.get(key).is_some_and(|(share, identity, _)| {
                    *root.spec == *share && root.identity == *identity
                })
            })
        {
            for (key, root) in &mut state.roots {
                root.rules = opened.get(key).and_then(|(_, _, rules)| rules.clone());
            }
            return Ok(());
        }
        state.generation = state.generation.checked_add(1).ok_or_else(invalid)?;
        let generation = state.generation;
        let mut roots = BTreeMap::new();
        for (key, (share, identity, rules)) in opened {
            let mut root = match state.roots.get(&key) {
                Some(root) if *root.spec == share && root.identity == identity => root.clone(),
                _ => Root::new(share, identity, generation),
            };
            root.rules = rules;
            roots.insert(key, root);
        }
        state.roots = roots;
        Ok(())
    }
    pub(super) fn with_snapshot<T>(
        &self,
        run: impl FnOnce(&Snapshot) -> io::Result<T>,
    ) -> io::Result<T> {
        let state = self.state.read().unwrap_or_else(PoisonError::into_inner);
        let roots = if state.is_closed {
            BTreeMap::new()
        } else {
            state.roots.clone()
        };
        run(&Snapshot {
            generation: state.generation,
            roots,
        })
    }
    /// [`Self::with_hidden`] for a guest that has not proven who it is: until [`Self::open`] it
    /// finds no folder, whatever [`Self::replace`] was given.
    pub fn closed(hidden: Vec<PathBuf>) -> Self {
        let mut roots = Self::with_hidden(hidden);
        roots
            .state
            .get_mut()
            .unwrap_or_else(PoisonError::into_inner)
            .is_closed = true;
        roots
    }
    /// Serves the folders from now on. Touches none of them.
    pub fn open(&self) {
        let mut state = self.state.write().unwrap_or_else(PoisonError::into_inner);
        if std::mem::take(&mut state.is_closed) {
            state.generation += 1;
        }
    }
}
fn is_valid_key(key: &str) -> bool {
    !key.is_empty()
        && key.len() <= 32
        && key
            .bytes()
            .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-')
}
#[derive(Clone)]
pub(super) struct Snapshot {
    pub generation: u64,
    pub roots: BTreeMap<String, Root>,
}
pub(super) struct Location {
    pub directory: Directory,
    /// The last component as it is named on disk.
    pub name: Option<String>,
    pub key: String,
    /// The components below the share as the guest names them.
    pub relative: Vec<String>,
    pub read_only: bool,
    pub side: Side,
    /// A disk location or inside one: hidden whatever the share's rules say.
    pub is_disk_location: bool,
    /// What the path is to the share's hidden folders; `None` when it has none.
    pub visibility: Option<Visibility>,
}
impl Snapshot {
    pub fn location(&self, path: &str) -> io::Result<Location> {
        self.locate(path, View::resolve)
    }
    /// Where a folder made at `path` goes.
    pub fn new_folder(&self, path: &str) -> io::Result<Location> {
        self.locate(path, View::resolve_new)
    }
    fn locate(
        &self,
        path: &str,
        resolve: impl Fn(&View, Directory, &str) -> io::Result<Place>,
    ) -> io::Result<Location> {
        let parts = parts(path)?;
        let key = parts.first().ok_or_else(invalid)?.clone();
        let root = self.roots.get(&key).ok_or_else(not_found)?;
        let mut directory = Directory::root(&root.spec.path)?;
        if platform::identity(directory.file())? != root.identity {
            return Err(denied());
        }
        let relative = parts[1..].to_vec();
        if root.is_disk_location && relative.len() > 1 {
            return Err(not_found());
        }
        let mut names = relative.clone();
        let mut side = Side::Share;
        let mut tracker = root.rules.clone().map(Tracker::new);
        if let Some(view) = &root.view {
            side = Side::ViewTop;
            if let Some(first) = relative.first() {
                let place = match relative.len() {
                    1 => resolve(view, directory, first)?,
                    _ => view.resolve(directory, first)?,
                };
                directory = place.directory;
                names[0] = place.name;
                side = place.side;
                if let (Side::Library { .. }, Some(tracker)) = (&side, &mut tracker) {
                    tracker.leave();
                }
            }
        }
        for part in names.iter().take(names.len().saturating_sub(1)) {
            let child = locations::enter(&directory, part)?;
            if let Some(tracker) = &mut tracker {
                tracker.enter(&directory, part, &child)?;
            }
            directory = child;
        }
        let name = names.last().cloned();
        let is_disk_location = match &name {
            Some(name) if !root.is_disk_location => locations::is_at(&directory, name)?,
            _ => root.is_disk_location,
        };
        let visibility = tracker
            .filter(|_| !is_disk_location)
            .map(|tracker| tracker.finish(&directory, name.as_deref()))
            .transpose()?;
        Ok(Location {
            directory,
            name,
            key,
            relative,
            read_only: root.spec.read_only,
            side,
            is_disk_location,
            visibility,
        })
    }
    pub fn view(&self, key: &str) -> Option<&View> {
        self.roots.get(key)?.view.as_deref()
    }
    /// The generation a handle opened under `key` now has to carry; the empty key is the
    /// share root table.
    pub fn generation_of(&self, key: &str) -> Option<u64> {
        if key.is_empty() {
            Some(self.generation)
        } else {
            self.roots.get(key).map(|root| root.generation)
        }
    }
    pub fn root_valid(&self, key: &str) -> io::Result<()> {
        let root = self.roots.get(key).ok_or_else(not_found)?;
        if platform::identity(Directory::root(&root.spec.path)?.file())? != root.identity {
            return Err(denied());
        }
        Ok(())
    }
    pub fn is_writable(&self, key: &str) -> io::Result<()> {
        let root = self.roots.get(key).ok_or_else(not_found)?;
        if root.spec.read_only {
            return Err(denied());
        }
        self.root_valid(key)
    }
}
impl Location {
    pub fn writable(&self) -> io::Result<()> {
        if self.read_only {
            Err(denied())
        } else {
            Ok(())
        }
    }
    pub fn name(&self) -> io::Result<&OsStr> {
        self.name.as_deref().map(OsStr::new).ok_or_else(denied)
    }
    pub fn child_dir(&self) -> io::Result<Directory> {
        match &self.name {
            Some(name) => self.directory.child(OsStr::new(name)),
            None => Err(invalid()),
        }
    }
}
pub(super) fn parts(path: &str) -> io::Result<Vec<String>> {
    if path.len() > 32768 || path.contains(['\0', '\\']) || path.chars().any(char::is_control) {
        return Err(invalid());
    }
    let mut parts = Vec::new();
    for part in path.split('/') {
        match part {
            "" | "." => {}
            ".." => {
                if parts.pop().is_none() {
                    return Err(denied());
                }
            }
            _ => {
                if part.len() > 255 || part.contains(':') {
                    return Err(invalid());
                }
                parts.push(part.to_owned());
            }
        }
    }
    Ok(parts)
}
pub(super) fn normalized(path: &str) -> io::Result<String> {
    Ok(format!("/{}", parts(path)?.join("/")))
}
pub(super) fn denied() -> io::Error {
    io::Error::new(
        io::ErrorKind::PermissionDenied,
        "shared path is not permitted",
    )
}
pub(super) fn invalid() -> io::Error {
    io::Error::new(io::ErrorKind::InvalidInput, "invalid shared path")
}
pub(super) fn not_found() -> io::Error {
    io::Error::new(io::ErrorKind::NotFound, "shared path does not exist")
}
pub(super) fn link_text(
    snapshot: &Snapshot,
    location: &Location,
    target: &Path,
) -> io::Result<String> {
    let value = target.to_str().ok_or_else(invalid)?;
    let converted = if target.is_absolute() {
        let root = &snapshot
            .roots
            .get(&location.key)
            .ok_or_else(denied)?
            .spec
            .path;
        let suffix = target.strip_prefix(root).map_err(|_| denied())?;
        format!(
            "/{}/{}",
            location.key,
            suffix.to_string_lossy().replace('\\', "/")
        )
    } else {
        value.replace('\\', "/")
    };
    let base = format!(
        "/{}/{}",
        location.key,
        location.relative[..location.relative.len().saturating_sub(1)].join("/")
    );
    let resolved = if converted.starts_with('/') {
        normalized(&converted)?
    } else {
        normalized(&format!("{base}/{converted}"))?
    };
    if parts(&resolved)?.first() != Some(&location.key) {
        return Err(denied());
    }
    Ok(converted)
}
