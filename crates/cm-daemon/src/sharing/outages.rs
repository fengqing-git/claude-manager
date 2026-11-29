//! The shared folders the daemon's look every few seconds keeps finding unusable: since when and
//! why, in memory only, for the log and for Shared Folders ("unreachable since"). Each turn is
//! logged once: when a folder stops being usable, when the reason changes while it is out, and
//! when it can be used again, with how long it was out.

use std::collections::{BTreeMap, BTreeSet};
use std::sync::{Mutex, MutexGuard, PoisonError};
use std::time::Duration;

use cm_model::FolderId;
use jiff::Timestamp;

use super::Unusable;

#[derive(Debug, Default)]
pub(crate) struct Outages {
    open: Mutex<BTreeMap<FolderId, Outage>>,
}

#[derive(Debug, Clone)]
struct Outage {
    since: Timestamp,
    why: Unusable,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Turn {
    /// The folder stopped being usable.
    Out {
        folder: FolderId,
        path: String,
        why: Unusable,
    },
    /// Still unusable, for another reason now.
    Changed {
        folder: FolderId,
        path: String,
        why: Unusable,
        since: Timestamp,
    },
    /// Usable again.
    Back {
        folder: FolderId,
        path: String,
        was: Unusable,
        out_for: Duration,
    },
}

impl Outages {
    /// When the daemon first found each folder it still finds unusable.
    pub(crate) fn since(&self) -> BTreeMap<FolderId, Timestamp> {
        self.lock()
            .iter()
            .map(|(folder, outage)| (*folder, outage.since))
            .collect()
    }

    /// Takes what one look found of every folder some account sees, and returns what turned.
    /// Folders not among them (removed, or seen by no account now) are forgotten quietly.
    pub(crate) fn observe<'a>(
        &self,
        found: impl IntoIterator<Item = (FolderId, &'a str, Option<&'a Unusable>)>,
        now: Timestamp,
    ) -> Vec<Turn> {
        let mut open = self.lock();
        let mut seen = BTreeSet::new();
        let mut turns = Vec::new();
        for (folder, path, why) in found {
            seen.insert(folder);
            let path = path.to_owned();
            let turn = match (open.remove(&folder), why) {
                (None, None) => None,
                (None, Some(why)) => {
                    open.insert(
                        folder,
                        Outage {
                            since: now,
                            why: why.clone(),
                        },
                    );
                    Some(Turn::Out {
                        folder,
                        path,
                        why: why.clone(),
                    })
                }
                (Some(outage), None) => Some(Turn::Back {
                    folder,
                    path,
                    out_for: Duration::try_from(now.duration_since(outage.since))
                        .unwrap_or(Duration::ZERO),
                    was: outage.why,
                }),
                (Some(outage), Some(why)) => {
                    let turn = (outage.why != *why).then(|| Turn::Changed {
                        folder,
                        path,
                        why: why.clone(),
                        since: outage.since,
                    });
                    open.insert(
                        folder,
                        Outage {
                            since: outage.since,
                            why: why.clone(),
                        },
                    );
                    turn
                }
            };
            turns.extend(turn);
        }
        open.retain(|folder, _| seen.contains(folder));
        turns
    }

    fn lock(&self) -> MutexGuard<'_, BTreeMap<FolderId, Outage>> {
        self.open.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

impl Turn {
    pub(crate) fn folder(&self) -> FolderId {
        match self {
            Self::Out { folder, .. } | Self::Changed { folder, .. } | Self::Back { folder, .. } => {
                *folder
            }
        }
    }

    pub(crate) fn log(&self) {
        match self {
            Self::Out { path, why, .. } => tracing::warn!(
                folder = %path,
                why = why.why,
                cause = why.reason(),
                errno = why.errno.as_deref(),
                "a shared folder cannot be used now; the accounts that see it get it once it can"
            ),
            Self::Changed {
                path, why, since, ..
            } => tracing::warn!(
                folder = %path,
                why = why.why,
                cause = why.reason(),
                errno = why.errno.as_deref(),
                %since,
                "a shared folder still cannot be used, now for another reason"
            ),
            Self::Back {
                path, was, out_for, ..
            } => tracing::info!(
                folder = %path,
                was = was.why,
                cause = was.reason(),
                errno = was.errno.as_deref(),
                out_for_secs = out_for.as_secs(),
                "a shared folder can be used again"
            ),
        }
    }
}

#[cfg(test)]
mod tests {
    use cm_proto::FolderCause;
    use jiff::SignedDuration;

    use super::*;

    const PATH: &str = "/Volumes/Disk/app";

    fn refused() -> Unusable {
        Unusable {
            why: "inaccessible",
            cause: Some(FolderCause::Refused),
            errno: Some("EPERM".into()),
        }
    }

    fn at(minutes: i64) -> Timestamp {
        Timestamp::UNIX_EPOCH + SignedDuration::from_mins(minutes)
    }

    #[test]
    fn a_folder_that_goes_out_and_comes_back_turns_once_each_way() {
        let outages = Outages::default();
        let folder = FolderId::generate();
        let why = refused();

        assert!(outages.observe([(folder, PATH, None)], at(0)).is_empty());
        assert_eq!(
            outages.observe([(folder, PATH, Some(&why))], at(1)),
            [Turn::Out {
                folder,
                path: PATH.into(),
                why: why.clone()
            }]
        );
        for minute in 2..36 {
            assert!(
                outages
                    .observe([(folder, PATH, Some(&why))], at(minute))
                    .is_empty(),
                "noted once"
            );
        }
        assert_eq!(outages.since().get(&folder), Some(&at(1)));
        assert_eq!(
            outages.observe([(folder, PATH, None)], at(36)),
            [Turn::Back {
                folder,
                path: PATH.into(),
                was: why,
                out_for: Duration::from_secs(35 * 60)
            }]
        );
        assert!(outages.since().is_empty(), "nothing is out any more");
        assert!(outages.observe([(folder, PATH, None)], at(37)).is_empty());
    }

    #[test]
    fn another_reason_while_out_turns_and_keeps_since() {
        let outages = Outages::default();
        let folder = FolderId::generate();
        outages.observe([(folder, PATH, Some(&refused()))], at(0));
        let gone = Unusable {
            why: "missing",
            cause: Some(FolderCause::DiskMissing),
            errno: None,
        };
        assert_eq!(
            outages.observe([(folder, PATH, Some(&gone))], at(5)),
            [Turn::Changed {
                folder,
                path: PATH.into(),
                why: gone.clone(),
                since: at(0)
            }]
        );
        assert!(
            outages
                .observe([(folder, PATH, Some(&gone))], at(6))
                .is_empty()
        );
        assert_eq!(outages.since().get(&folder), Some(&at(0)));
    }

    #[test]
    fn folders_no_account_sees_are_forgotten_quietly() {
        let outages = Outages::default();
        let (one, two) = (FolderId::generate(), FolderId::generate());
        let why = refused();
        outages.observe([(one, PATH, Some(&why)), (two, "/x", Some(&why))], at(0));
        assert!(outages.observe([(two, "/x", Some(&why))], at(1)).is_empty());
        assert_eq!(outages.since().keys().copied().collect::<Vec<_>>(), [two]);
        assert_eq!(
            outages.observe([(one, PATH, Some(&why))], at(2)).len(),
            1,
            "out again, from now"
        );
        assert_eq!(outages.since().get(&one), Some(&at(2)));
    }

    #[test]
    fn a_clock_set_back_does_not_make_the_outage_negative() {
        let outages = Outages::default();
        let folder = FolderId::generate();
        outages.observe([(folder, PATH, Some(&refused()))], at(10));
        assert!(matches!(
            outages.observe([(folder, PATH, None)], at(5)).as_slice(),
            [Turn::Back { out_for, .. }] if *out_for == Duration::ZERO
        ));
    }
}
