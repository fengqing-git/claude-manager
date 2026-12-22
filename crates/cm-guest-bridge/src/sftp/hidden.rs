//! Claude Manager's own folders stay out of the guest's sight when a shared folder contains
//! them. Inside a hidden folder every request finds nothing, as if it did not exist. At its own
//! name reads find nothing (NotFound) and changes are refused (PermissionDenied). The folders on
//! the way to it may be read and made but never moved, removed or replaced, so the guest cannot
//! bring a hidden folder into being under any name.
//!
//! Disk locations, which may be on a disk that does not answer, are also hidden by their name in
//! every share and never waited for: see `locations.rs`.
use super::platform::{self, Directory};
use super::roots::{Location, denied, not_found};
use std::ffi::{OsStr, OsString};
use std::io;
use std::sync::Arc;

pub(super) mod locations;
mod survey;
pub(super) use survey::Hidden;
use survey::Remembered;

pub(super) type Identity = (u64, u64);

#[derive(Clone)]
struct Name {
    folded: String,
    real: OsString,
}

impl Name {
    fn new(real: &OsStr) -> Self {
        Self {
            folded: fold(real),
            real: real.to_owned(),
        }
    }
}

/// Each character through its simple (one-to-one) uppercase mapping, as NTFS compares names.
/// On a case-sensitive filesystem this only hides more.
fn fold(name: &OsStr) -> String {
    name.to_string_lossy().chars().map(upper).collect()
}

fn upper(character: char) -> char {
    let mut upper = character.to_uppercase();
    match (upper.next(), upper.next()) {
        (Some(single), None) => single,
        _ => character,
    }
}

fn starts(names: &[Name], prefix: &[Name]) -> bool {
    names.len() >= prefix.len()
        && names
            .iter()
            .zip(prefix)
            .all(|(name, other)| name.folded == other.folded)
}

fn is_at(names: &[Name], position: &[String]) -> bool {
    names
        .iter()
        .zip(position)
        .all(|(name, folded)| name.folded == *folded)
}

pub(super) struct Rules {
    /// Below the share root, the names leading to each hidden folder inside it.
    chains: Vec<Vec<Name>>,
    remembered: Arc<Remembered>,
}

impl Rules {
    fn is_hidden_identity(&self, identity: Identity) -> bool {
        self.remembered.contains(identity)
    }

    fn is_hidden(&self, position: &[String]) -> bool {
        self.chains
            .iter()
            .any(|chain| chain.len() == position.len() && is_at(chain, position))
    }

    /// The names one step further on the way to a hidden folder from `position`.
    fn next(&self, position: &[String]) -> Vec<&Name> {
        let mut next: Vec<&Name> = Vec::new();
        for chain in &self.chains {
            if chain.len() > position.len()
                && is_at(chain, position)
                && !next
                    .iter()
                    .any(|name| name.folded == chain[position.len()].folded)
            {
                next.push(&chain[position.len()]);
            }
        }
        next
    }

    /// Where `name` inside `parent`, the folder at `position`, lies on the way to a hidden
    /// folder; `None` once off every way. `identity` is the entry's when it is a folder.
    fn follow(
        &self,
        parent: &Directory,
        position: &[String],
        name: &str,
        identity: Option<Identity>,
    ) -> io::Result<Option<Vec<String>>> {
        let next = self.next(position);
        let folded = fold(OsStr::new(name));
        let mut step = next
            .iter()
            .find(|candidate| candidate.folded == folded)
            .map(|candidate| candidate.folded.clone());
        // Another name for the same folder (an 8.3 short name, another Unicode normalization)
        // shows only in its identity, and the folder may have appeared since the last survey.
        if step.is_none()
            && let Some(identity) = identity
        {
            for candidate in &next {
                if parent.probe(&candidate.real)? == Some(identity) {
                    step = Some(candidate.folded.clone());
                    break;
                }
            }
        }
        Ok(step.map(|step| {
            let mut position = position.to_vec();
            position.push(step);
            position
        }))
    }
}

/// Follows one request's walk through a share that contains hidden folders.
pub(super) struct Tracker {
    rules: Arc<Rules>,
    /// The folded names from the share root while the walk is on the way to a hidden folder.
    position: Option<Vec<String>>,
}

impl Tracker {
    pub fn new(rules: Arc<Rules>) -> Self {
        Self {
            rules,
            position: Some(Vec::new()),
        }
    }

    /// The walk went on outside the share's own folders (a conversation view's library).
    pub fn leave(&mut self) {
        self.position = None;
    }

    pub fn enter(&mut self, parent: &Directory, name: &str, child: &Directory) -> io::Result<()> {
        let identity = platform::identity(child.file())?;
        if self.rules.is_hidden_identity(identity) {
            return Err(not_found());
        }
        if let Some(position) = self.position.take() {
            self.position = self.rules.follow(parent, &position, name, Some(identity))?;
        }
        if self
            .position
            .as_deref()
            .is_some_and(|position| self.rules.is_hidden(position))
        {
            return Err(not_found());
        }
        Ok(())
    }

    /// What the last component, `name` inside `parent`, is to the hidden folders.
    pub fn finish(self, parent: &Directory, name: Option<&str>) -> io::Result<Visibility> {
        let Self { rules, position } = self;
        let Some(name) = name else {
            return Ok(Visibility {
                rules,
                position,
                reach: Reach::Clear,
            });
        };
        let identity = parent.probe(OsStr::new(name))?;
        let position = match position {
            _ if identity.is_some_and(|identity| rules.is_hidden_identity(identity)) => {
                return Ok(Visibility {
                    rules,
                    position: None,
                    reach: Reach::Hidden,
                });
            }
            Some(position) => rules.follow(parent, &position, name, identity)?,
            None => None,
        };
        let reach = match &position {
            None => Reach::Clear,
            Some(position) if rules.is_hidden(position) => Reach::Hidden,
            Some(_) => Reach::Ancestor,
        };
        Ok(Visibility {
            rules,
            position: position.filter(|_| reach == Reach::Ancestor),
            reach,
        })
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Reach {
    Clear,
    /// A folder on the way to a hidden folder, whether or not it exists yet.
    Ancestor,
    Hidden,
}

/// What a located path is to the hidden folders of its share.
pub(super) struct Visibility {
    rules: Arc<Rules>,
    /// The located folder's place on the way to a hidden folder, for listing it.
    position: Option<Vec<String>>,
    reach: Reach,
}

impl Visibility {
    /// Whether a listing of the located folder leaves out its entry `name`.
    pub fn hides_name(&self, name: &str) -> bool {
        self.position.as_ref().is_some_and(|position| {
            let mut entry = position.clone();
            entry.push(fold(OsStr::new(name)));
            self.rules.is_hidden(&entry)
        })
    }

    /// Whether a listing leaves out a folder with `identity`, wherever the host moved it.
    pub fn hides_identity(&self, identity: Identity) -> bool {
        self.rules.is_hidden_identity(identity)
    }
}

impl Location {
    fn reach(&self) -> Reach {
        // A share's own root stays, showing nothing.
        if self.is_disk_location && self.name.is_some() {
            return Reach::Hidden;
        }
        self.visibility
            .as_ref()
            .map_or(Reach::Clear, |visibility| visibility.reach)
    }

    pub fn check_visible(&self) -> io::Result<()> {
        if self.reach() == Reach::Hidden {
            return Err(not_found());
        }
        Ok(())
    }

    /// Creating, removing, renaming (either side), linking or changing attributes.
    pub fn check_changeable(&self) -> io::Result<()> {
        if self.reach() != Reach::Clear {
            return Err(denied());
        }
        Ok(())
    }

    /// A missing folder on the way to a hidden one may be made: what it will hold stays hidden.
    pub fn check_new_folder(&self) -> io::Result<()> {
        if self.reach() == Reach::Hidden {
            return Err(denied());
        }
        Ok(())
    }
}

#[cfg(test)]
mod location_tests;
#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn folding_maps_each_character_to_its_single_uppercase() {
        assert_eq!(fold(OsStr::new("AppData.é")), "APPDATA.É");
        assert_eq!(fold(OsStr::new("straße")), "STRAßE");
    }
}
