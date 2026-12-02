//! Whether a conversation started inside a shared folder. A working directory written the way
//! Linux or this computer names the folder says so by itself; one written otherwise is followed
//! to the folder it leads to (`follow.rs`, macOS only), because a project folder on this computer
//! may be reached through a symbolic link. Only those two let a conversation in: following never
//! takes away what the text says, and a folder that cannot be found now lets nothing in until it
//! can. Blocking.

use std::path::Path;
use std::sync::Arc;

use crate::{MAX_CWD, Rules, Said};

/// Working directories written outside a shared folder that are followed for one project.
const MAX_FOLLOWED: usize = 256;

/// Where a conversation's working directory is, against one shared folder.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Standing {
    /// The shared folder or inside it, as it is written.
    Inside,
    /// Written otherwise, but it leads to this folder, which is the shared folder or inside it;
    /// as this computer names it.
    Linked(String),
    Outside,
    /// It cannot be found now, as when its disk is not mounted.
    Unresolved,
}

impl Standing {
    pub fn is_inside(&self) -> bool {
        matches!(self, Self::Inside | Self::Linked(_))
    }
}

/// Why a library folder stays hidden from an account.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Hidden {
    /// A conversation in it started outside the shared folder.
    Outside,
    /// Where one of them started cannot be found now, and none started outside.
    Unresolved,
    /// No conversation says where it started, or one does not, and the folder's code may be of a
    /// project elsewhere.
    Unproven,
    /// Not every conversation in it could be read.
    Unread,
}

impl Hidden {
    /// As the log names it.
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Outside => "outside",
            Self::Unresolved => "unresolved",
            Self::Unproven => "unproven",
            Self::Unread => "unread",
        }
    }
}

/// Whether a library folder is an account's, by what its conversations say.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Verdict {
    /// Each is written inside the shared folder.
    Inside,
    /// Each is inside, some only through a link. Such a folder never takes the place of the
    /// account's own folder of the same name: that is where its conversations went while this
    /// one could not be told to be its.
    Linked,
    /// None says where it started. Nor does such a folder take the place of the account's own.
    Unsaid,
    Hidden(Hidden),
}

impl Verdict {
    /// Whether a listing on this computer keeps it until the folder or the rules change. Any
    /// other rests on a link, on what is not there now or on a record still to come, and is
    /// worked out again. The file servers keep none for good ([`crate::Project`]).
    pub fn is_lasting(self) -> bool {
        matches!(self, Self::Inside | Self::Hidden(Hidden::Outside))
    }

    /// Whether the account sees the folder, when it has or has not a folder of its own by the
    /// name this one is shown under.
    pub fn is_shown(self, has_own: impl FnOnce() -> bool) -> bool {
        match self {
            Self::Inside => true,
            Self::Linked | Self::Unsaid => !has_own(),
            Self::Hidden(_) => false,
        }
    }
}

/// Judges conversations by one account's rules, looking at the disks at most once for each
/// working directory; made anew for each answer.
pub struct Judge<'a> {
    rules: &'a Rules,
    #[cfg(target_os = "macos")]
    follower: crate::follow::Follower,
}

impl<'a> Judge<'a> {
    pub fn new(rules: &'a Rules) -> Self {
        Self {
            rules,
            #[cfg(target_os = "macos")]
            follower: crate::follow::Follower::default(),
        }
    }

    /// Where `cwd`, a conversation's working directory, is against shared folder `folder`.
    pub fn standing(&self, folder: usize, cwd: &str) -> Standing {
        if self.rules.belongs(folder, cwd) {
            return Standing::Inside;
        }
        let Some(shared) = self.rules.folders.get(folder) else {
            return Standing::Outside;
        };
        if cwd.len() > MAX_CWD {
            return Standing::Outside;
        }
        self.leads_into(&shared.host_path, cwd)
    }

    /// `cwd`, which a conversation in the project folder `project` names, as it is listed: one
    /// that a library folder's conversation got to through a link is the folder itself, the way
    /// Linux knows it.
    pub fn listed(&self, project: &Path, cwd: String) -> String {
        let shown = project
            .file_name()
            .and_then(|name| self.rules.shown_name(name.to_str()?));
        match shown.map(|(_, folder)| self.standing(folder, &cwd)) {
            Some(Standing::Linked(path)) => path,
            _ => cwd,
        }
    }

    /// Whether a library folder belongs to shared folder `folder`, by the working directories of
    /// conversations in it.
    pub fn verdict<'c>(&self, folder: usize, cwds: impl IntoIterator<Item = &'c str>) -> Verdict {
        let mut verdict = Verdict::Unsaid;
        for cwd in cwds {
            verdict = match (verdict, self.standing(folder, cwd)) {
                // One that started elsewhere decides.
                (_, Standing::Outside) => return Verdict::Hidden(Hidden::Outside),
                (hidden @ Verdict::Hidden(_), _) => hidden,
                (_, Standing::Unresolved) => Verdict::Hidden(Hidden::Unresolved),
                (Verdict::Linked, _) | (_, Standing::Linked(_)) => Verdict::Linked,
                (_, Standing::Inside) => Verdict::Inside,
            };
        }
        verdict
    }

    /// Whether the library folder `host_name` is shown to the account as shared folder
    /// `folder`'s, by what all its conversations say. Without a word from them, or with one that
    /// may say elsewhere out of what was read, its code has to.
    pub fn project(&self, folder: usize, host_name: &str, said: &Said) -> Verdict {
        let is_written_inside = |cwd: &&Arc<str>| self.rules.belongs(folder, cwd);
        let odd = said.cwds.iter().filter(|cwd| !is_written_inside(cwd));
        if odd.count() > MAX_FOLLOWED {
            return Verdict::Hidden(Hidden::Unread);
        }
        let verdict = self.verdict(folder, said.cwds.iter().map(|cwd| &**cwd));
        match verdict {
            Verdict::Hidden(_) => verdict,
            _ if !said.is_complete => Verdict::Hidden(Hidden::Unread),
            _ if (verdict == Verdict::Unsaid || said.has_unsaid)
                && !self.is_told_by_code(folder, host_name) =>
            {
                Verdict::Hidden(Hidden::Unproven)
            }
            _ => verdict,
        }
    }

    /// Whether the library folder `host_name`, which need not exist, can only be of a project
    /// inside shared folder `folder`: such a folder may be made, or shown before its
    /// conversations say anything.
    pub fn is_told_by_code(&self, folder: usize, host_name: &str) -> bool {
        self.rules
            .folders
            .get(folder)
            .is_some_and(|folder| crate::code::is_only_inside(folder, host_name))
    }

    #[cfg(target_os = "macos")]
    fn leads_into(&self, shared: &str, cwd: &str) -> Standing {
        use crate::follow::Followed;

        if !cwd.starts_with('/') {
            return Standing::Outside;
        }
        let follow = |path| self.follower.follow(path);
        let (Followed::To(shared_at), Followed::To(steps)) = (follow(shared), follow(cwd)) else {
            return Standing::Unresolved;
        };
        let Some(target) = shared_at.last() else {
            return Standing::Unresolved;
        };
        let Some(at) = steps.iter().rposition(|step| step.is_same(target)) else {
            return Standing::Outside;
        };
        let mut path = shared.trim_end_matches('/').to_owned();
        for step in &steps[at + 1..] {
            path.push('/');
            path.push_str(&step.name);
        }
        Standing::Linked(path)
    }

    /// Only macOS follows. On Windows a path in a record can lead to another computer (a UNC
    /// path, a mapped drive, or a link planted through a shared folder), and merely looking at
    /// one signs this computer in there.
    #[cfg(not(target_os = "macos"))]
    fn leads_into(&self, _: &str, _: &str) -> Standing {
        Standing::Outside
    }
}

#[cfg(all(test, target_os = "macos"))]
#[path = "standing_tests.rs"]
#[allow(clippy::unwrap_used)]
mod tests;
