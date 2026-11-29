//! Where the readings come from: this Mac's kernel, or a stand-in tests set.

use std::fmt::Write as _;
use std::io;

use serde::Serialize;

/// How many files the whole Mac has open, and the most it allows at once.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Reading {
    pub(crate) open: u64,
    pub(crate) limit: u64,
}

impl Reading {
    /// The share in use, in whole percent, rounded down.
    pub(crate) fn percent(self) -> u64 {
        self.open.saturating_mul(100) / self.limit.max(1)
    }

    /// Whether at least `percent` of the limit is in use.
    pub(crate) fn reaches(self, percent: u64) -> bool {
        u128::from(self.open) * 100 >= u128::from(self.limit) * u128::from(percent)
    }

    /// Whether a larger share is in use than in `other`.
    pub(crate) fn is_fuller_than(self, other: Self) -> bool {
        u128::from(self.open) * u128::from(other.limit)
            > u128::from(other.open) * u128::from(self.limit)
    }
}

/// One of this user's programs and the files it holds.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub(crate) struct Holder {
    pub(crate) name: String,
    pub(crate) pid: u32,
    pub(crate) open: u64,
}

pub(crate) trait Source: Send + Sync {
    /// The whole Mac's open files now. Blocking.
    fn read(&self) -> io::Result<Reading>;
    /// This user's `count` programs with the most open files, the most first. Blocking.
    fn holders(&self, count: usize) -> io::Result<Vec<Holder>>;
}

/// The kernel's own counts.
pub(super) struct ThisMac;

impl Source for ThisMac {
    fn read(&self) -> io::Result<Reading> {
        let count = cm_platform::open_file_count()?;
        Ok(Reading {
            open: count.open,
            limit: count.limit,
        })
    }

    fn holders(&self, count: usize) -> io::Result<Vec<Holder>> {
        Ok(cm_platform::open_file_holders(count)?
            .into_iter()
            .map(|holder| Holder {
                name: holder.name,
                pid: holder.pid,
                open: holder.open,
            })
            .collect())
    }
}

/// A reading that stays as set, for tests.
#[cfg(all(feature = "fake", unix))]
pub(crate) struct Fixed {
    pub(crate) reading: Reading,
    pub(crate) holders: Vec<Holder>,
}

#[cfg(all(feature = "fake", unix))]
impl Source for Fixed {
    fn read(&self) -> io::Result<Reading> {
        Ok(self.reading)
    }

    fn holders(&self, count: usize) -> io::Result<Vec<Holder>> {
        Ok(self.holders.iter().take(count).cloned().collect())
    }
}

/// The holders as one log field: `codex[812]=2400, node[90]=1300`.
pub(super) fn listed(holders: &[Holder]) -> String {
    let mut text = String::new();
    for (index, holder) in holders.iter().enumerate() {
        if index > 0 {
            text.push_str(", ");
        }
        let _ = write!(text, "{}[{}]={}", holder.name, holder.pid, holder.open);
    }
    text
}

/// The different program names among `holders`, the busiest first, at most `count`.
pub(super) fn names(holders: &[Holder], count: usize) -> Vec<String> {
    let mut names: Vec<String> = Vec::new();
    for holder in holders {
        if names.len() == count {
            break;
        }
        if !names.contains(&holder.name) {
            names.push(holder.name.clone());
        }
    }
    names
}

#[cfg(test)]
mod tests {
    use super::*;

    fn holder(name: &str, pid: u32, open: u64) -> Holder {
        Holder {
            name: name.into(),
            pid,
            open,
        }
    }

    #[test]
    fn shares_compare_without_rounding() {
        let reading = Reading {
            open: 86_015,
            limit: 122_880,
        };
        assert_eq!(reading.percent(), 69);
        assert!(!reading.reaches(70), "69.99 % is not 70 %");
        assert!(
            Reading {
                open: 86_016,
                ..reading
            }
            .reaches(70)
        );
        assert!(Reading { open: 3, limit: 4 }.is_fuller_than(Reading {
            open: 74,
            limit: 100
        }));
        assert!(!Reading { open: 3, limit: 4 }.is_fuller_than(Reading {
            open: 75,
            limit: 100
        }));
    }

    #[test]
    fn the_log_and_the_notification_name_the_busiest_programs() {
        let holders = [
            holder("codex", 812, 2400),
            holder("codex", 813, 2100),
            holder("node", 90, 1300),
            holder("Google Chrome", 77, 900),
            holder("zsh", 5, 30),
        ];
        assert_eq!(listed(&holders[..2]), "codex[812]=2400, codex[813]=2100");
        assert_eq!(listed(&[]), "");
        assert_eq!(names(&holders, 3), ["codex", "node", "Google Chrome"]);
        assert_eq!(names(&holders, 1), ["codex"]);
    }
}
