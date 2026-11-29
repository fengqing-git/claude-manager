//! The checks the Windows browser core makes before it converts a profile copy, repeated here
//! (`SafeRoot` and `Files` in `scripts/browser/profile_crypto/cm_profile_crypto_io_win.cc`).
//! The core answers only `unsafe_profile`; this finds the first rule the same folder breaks.
//! Windows is asked through [`Volume`], with the plain paths and flags the core uses.

use std::collections::HashSet;
use std::ffi::OsString;
use std::path::{Path, PathBuf};

pub(crate) const DIRECTORY: u32 = 0x10;
pub(crate) const REPARSE_POINT: u32 = 0x400;
/// The core's executable is not long-path aware, so Windows refuses it longer paths.
const MAX_PATH_LENGTH: usize = 259;
const MAX_FILES: usize = 100_000;
/// Well past where the core gives up; only bounds this check's own work.
pub(crate) const MAX_ENTRIES: usize = 2 * MAX_FILES;

pub(crate) const SYSTEM: &str = "S-1-5-18";
pub(crate) const ADMINISTRATORS: &str = "S-1-5-32-544";
/// Chromium's `lpacChromeNetworkSandbox` capability, the one other writer the core accepts.
pub(crate) const NETWORK_SANDBOX: &str = "S-1-15-3-1024-1528657515-1944437972-2795272136-1227674495-293963776-353393192-4060142787-1908764039";

const INHERIT_ONLY: u8 = 0x08;
const ACCESS_ALLOWED: u8 = 0;
const ACCESS_DENIED: u8 = 1;
/// FILE_WRITE_DATA, FILE_APPEND_DATA, FILE_WRITE_EA, FILE_DELETE_CHILD, FILE_WRITE_ATTRIBUTES,
/// DELETE, WRITE_DAC, WRITE_OWNER, GENERIC_WRITE and GENERIC_ALL: what the core counts as writing.
const WRITES: u32 =
    0x2 | 0x4 | 0x10 | 0x40 | 0x100 | 0x1_0000 | 0x4_0000 | 0x8_0000 | 0x4000_0000 | 0x1000_0000;

pub(crate) struct Ace {
    pub kind: u8,
    pub flags: u8,
    pub mask: u32,
    /// Only read for allowing entries.
    pub sid: String,
}

pub(crate) struct Security {
    pub owner: Option<String>,
    /// `None` for a missing (NULL) access list.
    pub dacl: Option<Vec<Ace>>,
}

/// One handle opened the way the core opens it.
pub(crate) struct Opened {
    pub attributes: u32,
    pub links: u32,
    pub security: Result<Security, u32>,
}

/// One directory's entries in the order Windows lists them, without `.` and `..`.
pub(crate) struct Listing {
    pub entries: Vec<(OsString, u32)>,
    pub error: Option<u32>,
}

/// What Windows answers the core. Errors are Win32 error codes.
pub(crate) trait Volume {
    fn attributes(&self, path: &Path) -> Result<u32, u32>;
    fn open(&self, path: &Path) -> Result<Opened, u32>;
    fn list(&self, directory: &Path) -> Listing;
}

/// Whose access the core accepts, and how other SIDs are named in the log.
pub(crate) struct Accounts<'a> {
    /// The core's TokenUser.
    pub user: &'a str,
    pub daemon: Option<&'a str>,
    pub capabilities: &'a [(&'static str, String)],
}

#[derive(Debug, PartialEq, Eq)]
pub(crate) enum Rule {
    /// The core cannot walk up a path that is not `X:\…`.
    PathForm,
    ReparseParent {
        depth: usize,
    },
    ParentAttributes {
        depth: usize,
        os_error: u32,
    },
    LongPath {
        length: usize,
    },
    Attributes {
        os_error: u32,
    },
    Open {
        os_error: u32,
    },
    ReparseEntry,
    KindChanged,
    HardLink {
        links: u32,
    },
    Security {
        os_error: u32,
    },
    MissingSecurity,
    Owner {
        sid_kind: String,
    },
    AceType {
        ace_type: u8,
    },
    ForeignWriteAce {
        sid_kind: String,
        mask: u32,
    },
    TooManyFiles {
        count: usize,
    },
    TooManyEntries {
        count: usize,
    },
    Enumeration {
        os_error: u32,
    },
}

#[derive(Debug, PartialEq, Eq)]
pub(crate) struct Finding {
    pub rule: Rule,
    /// Where, as [`super::profile_check_report::location`] describes it.
    pub at: String,
}

pub(crate) struct Report {
    pub finding: Option<Finding>,
    pub files: usize,
    pub root_owner: Option<String>,
}

/// Runs the core's checks over `root`, the profile path exactly as the core was given it.
pub(crate) fn check(volume: &impl Volume, root: &Path, accounts: &Accounts<'_>) -> Report {
    let mut walk = Walk {
        volume,
        root,
        accounts,
        plain: HashSet::new(),
        root_owner: None,
        files: 0,
    };
    let finding = if is_core_path(root) {
        walk.open(root, true).and_then(|()| walk.files()).err()
    } else {
        Some(Finding {
            rule: Rule::PathForm,
            at: ".".into(),
        })
    };
    Report {
        finding,
        files: walk.files,
        root_owner: walk.root_owner,
    }
}

fn is_core_path(root: &Path) -> bool {
    #[cfg(windows)]
    {
        root.to_str().is_some_and(is_drive_path)
    }
    #[cfg(not(windows))]
    {
        root.is_absolute()
    }
}

/// `X:\…`, the only spelling the core's walk up a path ends cleanly on.
pub(crate) fn is_drive_path(text: &str) -> bool {
    matches!(text.as_bytes(), [drive, b':', b'\\', ..] if drive.is_ascii_alphabetic())
}

struct Walk<'a, V> {
    volume: &'a V,
    root: &'a Path,
    accounts: &'a Accounts<'a>,
    /// Folders already found plain; the core asks again for every path, this only once.
    plain: HashSet<PathBuf>,
    root_owner: Option<String>,
    files: usize,
}

impl<V: Volume> Walk<'_, V> {
    fn finding(&self, rule: Rule, path: &Path) -> Finding {
        let at = path
            .strip_prefix(self.root)
            .map_or_else(|_| ".".into(), super::profile_check_report::location);
        Finding { rule, at }
    }

    /// `PlainParents`: every folder above `path`, up to the drive, is a folder and no link.
    fn parents(&mut self, path: &Path) -> Result<(), Finding> {
        for parent in path.ancestors().skip(1) {
            if self.plain.contains(parent) {
                break;
            }
            let depth = if parent.starts_with(self.root) {
                0
            } else {
                self.root
                    .components()
                    .count()
                    .saturating_sub(parent.components().count())
            };
            match self.volume.attributes(parent) {
                Err(os_error) => {
                    return Err(self.finding(Rule::ParentAttributes { depth, os_error }, parent));
                }
                Ok(attributes)
                    if attributes & DIRECTORY == 0 || attributes & REPARSE_POINT != 0 =>
                {
                    return Err(self.finding(Rule::ReparseParent { depth }, parent));
                }
                Ok(_) => {}
            }
            self.plain.insert(parent.to_owned());
        }
        Ok(())
    }

    /// `Open`, which `SafeRoot` and `SafeFile` both are.
    fn open(&mut self, path: &Path, directory: bool) -> Result<(), Finding> {
        self.parents(path)?;
        let length = utf16_length(path);
        if length > MAX_PATH_LENGTH {
            return Err(self.finding(Rule::LongPath { length }, path));
        }
        let opened = self
            .volume
            .open(path)
            .map_err(|os_error| self.finding(Rule::Open { os_error }, path))?;
        let rule = if opened.attributes & REPARSE_POINT != 0 {
            Some(Rule::ReparseEntry)
        } else if (opened.attributes & DIRECTORY != 0) != directory {
            Some(Rule::KindChanged)
        } else if !directory && opened.links != 1 {
            Some(Rule::HardLink {
                links: opened.links,
            })
        } else {
            self.private(path, opened.security).err()
        };
        rule.map_or(Ok(()), |rule| Err(self.finding(rule, path)))
    }

    /// `Private`: whose the entry is, and who else may change it.
    fn private(&mut self, path: &Path, security: Result<Security, u32>) -> Result<(), Rule> {
        let security = security.map_err(|os_error| Rule::Security { os_error })?;
        if path == self.root {
            self.root_owner.clone_from(&security.owner);
        }
        let (Some(owner), Some(dacl)) = (security.owner, security.dacl) else {
            return Err(Rule::MissingSecurity);
        };
        if owner != self.accounts.user && owner != SYSTEM && owner != ADMINISTRATORS {
            return Err(Rule::Owner {
                sid_kind: super::profile_check_report::sid_kind(&owner, self.accounts),
            });
        }
        for ace in dacl {
            if ace.flags & INHERIT_ONLY != 0 || ace.kind == ACCESS_DENIED {
                continue;
            }
            if ace.kind != ACCESS_ALLOWED {
                return Err(Rule::AceType { ace_type: ace.kind });
            }
            if ace.mask & WRITES != 0
                && ![self.accounts.user, SYSTEM, ADMINISTRATORS, NETWORK_SANDBOX]
                    .contains(&ace.sid.as_str())
            {
                return Err(Rule::ForeignWriteAce {
                    sid_kind: super::profile_check_report::sid_kind(&ace.sid, self.accounts),
                    mask: ace.mask,
                });
            }
        }
        Ok(())
    }

    /// `Files`, walked the way Chromium's `FileEnumerator` lists: one folder at a time, the
    /// most recently found folder next. Its errors only count once every entry passed.
    fn files(&mut self) -> Result<(), Finding> {
        let mut pending = vec![self.root.to_owned()];
        let mut deferred = None;
        let mut entries = 0;
        while let Some(directory) = pending.pop() {
            let pattern = utf16_length(&directory) + 2;
            if pattern > MAX_PATH_LENGTH {
                deferred.get_or_insert_with(|| {
                    self.finding(Rule::LongPath { length: pattern }, &directory)
                });
                continue;
            }
            let listing = self.volume.list(&directory);
            for (name, found) in listing.entries {
                entries += 1;
                if entries > MAX_ENTRIES {
                    return Err(self.finding(Rule::TooManyEntries { count: entries }, &directory));
                }
                let path = directory.join(&name);
                if found & DIRECTORY != 0
                    && self
                        .volume
                        .attributes(&path)
                        .is_ok_and(|attributes| attributes & REPARSE_POINT == 0)
                {
                    pending.push(path.clone());
                }
                // The process singleton holds this one file while the core checks.
                if directory == self.root && name == "lockfile" {
                    continue;
                }
                self.entry(&path)?;
            }
            if let Some(os_error) = listing.error {
                deferred.get_or_insert_with(|| {
                    self.finding(Rule::Enumeration { os_error }, &directory)
                });
            }
        }
        deferred.map_or(Ok(()), Err)
    }

    fn entry(&mut self, path: &Path) -> Result<(), Finding> {
        let length = utf16_length(path);
        if length > MAX_PATH_LENGTH {
            return Err(self.finding(Rule::LongPath { length }, path));
        }
        let attributes = self
            .volume
            .attributes(path)
            .map_err(|os_error| self.finding(Rule::Attributes { os_error }, path))?;
        if attributes & REPARSE_POINT != 0 {
            return Err(self.finding(Rule::ReparseEntry, path));
        }
        if attributes & DIRECTORY != 0 {
            return self.open(path, true);
        }
        self.open(path, false)?;
        if self.files >= MAX_FILES {
            return Err(self.finding(
                Rule::TooManyFiles {
                    count: self.files + 1,
                },
                path,
            ));
        }
        self.files += 1;
        Ok(())
    }
}

fn utf16_length(path: &Path) -> usize {
    #[cfg(windows)]
    {
        use std::os::windows::ffi::OsStrExt;
        path.as_os_str().encode_wide().count()
    }
    #[cfg(not(windows))]
    {
        path.as_os_str().to_string_lossy().encode_utf16().count()
    }
}

#[cfg(test)]
#[path = "profile_check_tests.rs"]
mod tests;
