//! What a project code says by itself. Codes are lossy (`/a/b-c` and `/a/b/c` share one), so one
//! says where its project is only when, of the folders on this computer now, exactly those inside
//! the shared folder have it. Listed for that are the folders above the shared one and those
//! whose names the code could spell; nothing is listed past a link, on another disk than the
//! folder holding it, or where macOS would ask the person first. Blocking.

use std::fs::{self, DirEntry};
use std::path::{Path, PathBuf};

use crate::{Folder, MAX_KEY, project_key, replaced};

/// Folders listed, and entries read in them, to tell one code.
const MAX_LISTED: usize = 256;
const MAX_ENTRIES: usize = 100_000;
/// Folders macOS asks the person about before letting an app list them, or that hold such ones.
#[cfg(target_os = "macos")]
const ASKED_ABOUT: [&str; 7] = [
    "Desktop",
    "Documents",
    "Downloads",
    "Library",
    "Movies",
    "Music",
    "Pictures",
];

/// Whether the project code `code`, in the library, is that of a folder inside the shared folder
/// on this computer and of no other folder here.
pub(crate) fn is_only_inside(folder: &Folder, code: &str) -> bool {
    let shared = Path::new(&folder.host_path);
    if !code.is_ascii() || !shared.is_absolute() {
        return false;
    }
    // Below a whole drive (`D:\`, `D--`) the rules write one separator more than its path has.
    let below_drive = code
        .strip_prefix(&folder.host_key)
        .filter(|rest| shared.parent().is_none() && rest.starts_with('-'))
        .map(|rest| format!("{}{}", folder.host_key, &rest[1..]));
    let mut walk = Walk {
        code: below_drive.as_deref().unwrap_or(code),
        listed: 0,
        entries: 0,
    };
    walk.is_inside(shared) && walk.is_outside(shared) == Some(false)
}

/// How a folder's path compares with the code.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Match {
    Same,
    /// Something below it may have the code.
    Above,
    Apart,
}

struct Walk<'a> {
    code: &'a str,
    listed: usize,
    entries: usize,
}

/// A folder on this computer, with the code its path makes before it is cut.
struct Place {
    path: PathBuf,
    spelled: String,
}

impl Place {
    fn of(path: &Path) -> Self {
        Self {
            path: path.to_owned(),
            spelled: replaced(&path.to_string_lossy()),
        }
    }

    fn child(&self, name: &str, spelled: &str) -> Self {
        // A root ends with the separator the name follows.
        let is_root = self.path.parent().is_none();
        let between = if is_root { "" } else { "-" };
        Self {
            path: self.path.join(name),
            spelled: format!("{}{between}{spelled}", self.spelled),
        }
    }
}

impl Walk<'_> {
    fn is_inside(&mut self, shared: &Path) -> bool {
        if !fs::symlink_metadata(shared).is_ok_and(|found| found.is_dir()) {
            return false;
        }
        let shared = Place::of(shared);
        match self.compare(&shared) {
            Match::Same => true,
            // What cannot be listed or told is not found.
            Match::Above => self.finds_below(&shared, false) == Some(true),
            Match::Apart => false,
        }
    }

    /// Whether a folder that is not in the shared one has the code; `None` when some place it
    /// could be cannot be looked at.
    fn is_outside(&mut self, shared: &Path) -> Option<bool> {
        let mut way: Vec<&Path> = shared.ancestors().collect();
        way.reverse();
        for step in way.windows(2) {
            let above = Place::of(step[0]);
            for (place, matched) in self.candidates(&above)? {
                if is_same_folder(&place.path, step[1]) {
                    continue;
                }
                if matched == Match::Same || self.finds_at(&above, &place, true)? {
                    return Some(true);
                }
            }
        }
        Some(false)
    }

    /// Whether something below `place`, which is in `above`, has the code.
    fn finds_at(&mut self, above: &Place, place: &Place, must_tell: bool) -> Option<bool> {
        if !may_list(&above.path, &place.path) {
            return None;
        }
        self.finds_below(place, must_tell)
    }

    fn finds_below(&mut self, folder: &Place, must_tell: bool) -> Option<bool> {
        let candidates = self.candidates(folder)?;
        if candidates
            .iter()
            .any(|(_, matched)| *matched == Match::Same)
        {
            return Some(true);
        }
        for (place, _) in candidates {
            match self.finds_at(folder, &place, must_tell) {
                Some(false) => {}
                None if !must_tell => {}
                found => return found,
            }
        }
        Some(false)
    }

    /// The folders in `folder` that have the code, or may hold one that has; `None` when it
    /// cannot be listed or is past the bounds.
    fn candidates(&mut self, folder: &Place) -> Option<Vec<(Place, Match)>> {
        self.listed += 1;
        if self.listed > MAX_LISTED {
            return None;
        }
        let mut found = Vec::new();
        for entry in fs::read_dir(&folder.path).ok()? {
            self.entries += 1;
            if self.entries > MAX_ENTRIES {
                return None;
            }
            let entry = entry.ok()?;
            let Ok(name) = entry.file_name().into_string() else {
                continue;
            };
            let place = [replaced(&name), replaced(&composed(&name))]
                .iter()
                .map(|spelled| folder.child(&name, spelled))
                .map(|place| (self.compare(&place), place))
                .find(|(matched, _)| *matched != Match::Apart);
            if let Some((matched, place)) = place
                && is_plain_folder(&entry)
            {
                found.push((place, matched));
            }
        }
        Some(found)
    }

    /// Letters compare without case, as the disks of this computer mostly do.
    fn compare(&self, place: &Place) -> Match {
        let is_cut = self.code.len() > MAX_KEY;
        let code = &self.code[..self.code.len().min(MAX_KEY)];
        let spelled = &place.spelled;
        if spelled.len() > code.len() {
            if !is_cut || !spelled[..code.len()].eq_ignore_ascii_case(code) {
                return Match::Apart;
            }
            let key = place.path.to_str().map(project_key);
            return if key.as_deref() == Some(self.code) {
                Match::Same
            } else {
                Match::Above
            };
        }
        if !code[..spelled.len()].eq_ignore_ascii_case(spelled) {
            return Match::Apart;
        }
        match code.as_bytes().get(spelled.len()) {
            Some(b'-') => Match::Above,
            Some(_) if place.path.parent().is_none() => Match::Above,
            Some(_) => Match::Apart,
            None if is_cut => Match::Above,
            None => Match::Same,
        }
    }
}

fn is_plain_folder(entry: &DirEntry) -> bool {
    // A link or a junction is not a folder here.
    entry.file_type().is_ok_and(|kind| kind.is_dir())
}

/// `text` with the combinations macOS may have taken apart in a file name put together again, as
/// far as their number of characters goes: Claude Code makes codes of composed names. Which
/// character stands for a combination does not matter, only that it is one.
fn composed(text: &str) -> String {
    const PLACEHOLDER: char = '\u{fffd}';
    let is_mark = |c: &char| matches!(*c, '\u{300}'..='\u{36f}' | '\u{3099}' | '\u{309a}');
    let mut put = String::with_capacity(text.len());
    let mut rest = text.chars().peekable();
    while let Some(c) = rest.next() {
        let mut is_combined = false;
        if matches!(c, '\u{1100}'..='\u{1112}')
            && rest
                .next_if(|c| matches!(c, '\u{1161}'..='\u{1175}'))
                .is_some()
        {
            rest.next_if(|c| matches!(c, '\u{11a8}'..='\u{11c2}'));
            is_combined = true;
        }
        while rest.next_if(is_mark).is_some() {
            is_combined = true;
        }
        put.push(if is_combined { PLACEHOLDER } else { c });
    }
    put
}

#[cfg(unix)]
fn is_same_folder(one: &Path, other: &Path) -> bool {
    use std::os::unix::fs::MetadataExt as _;

    let id = |path| {
        fs::symlink_metadata(path)
            .ok()
            .map(|metadata| (metadata.dev(), metadata.ino()))
    };
    one == other || id(one).is_some_and(|one| Some(one) == id(other))
}

#[cfg(not(unix))]
fn is_same_folder(one: &Path, other: &Path) -> bool {
    let plain = |path: &Path| path.to_string_lossy().to_lowercase();
    plain(one) == plain(other)
}

/// Whether `path`, a folder in `above`, is listed: never another disk, a placeholder a cloud
/// provider would fetch, or a folder macOS asks about.
#[cfg(target_os = "macos")]
fn may_list(above: &Path, path: &Path) -> bool {
    use std::os::macos::fs::MetadataExt as _;
    use std::os::unix::fs::MetadataExt as _;

    let is_asked_about = path.file_name().is_some_and(|name| {
        ASKED_ABOUT
            .iter()
            .any(|asked| name.eq_ignore_ascii_case(asked))
    });
    let (Ok(above), Ok(folder)) = (fs::symlink_metadata(above), fs::symlink_metadata(path)) else {
        return false;
    };
    !is_asked_about
        && above.dev() == folder.dev()
        && folder.st_flags() & crate::follow::DATALESS == 0
}

/// A folder mounted from another disk is a reparse point, which is not a plain folder.
#[cfg(not(target_os = "macos"))]
fn may_list(_: &Path, _: &Path) -> bool {
    true
}

#[cfg(test)]
#[path = "code_tests.rs"]
#[allow(clippy::unwrap_used)]
mod tests;
