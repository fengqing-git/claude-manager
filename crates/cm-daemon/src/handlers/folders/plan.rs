//! How a folder being shared fits with the folders shared already. Shared folders never
//! overlap: a folder inside a shared one is covered by it, and a folder around shared ones
//! replaces them.

use cm_model::{FolderId, InstanceId};
use cm_store::FolderRecord;

use super::containment::is_inside;

#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) enum Plan {
    /// The folder is shared already; the accounts are added to it.
    Existing(FolderId),
    /// It lies inside a shared folder that every account can see already. Nothing changes.
    Covered(FolderId),
    /// It lies inside a shared folder that some accounts can't see. Letting them see it means
    /// sharing the whole covering folder with them, which needs the user's consent.
    CoveredWithout {
        folder: FolderId,
        missing: Vec<InstanceId>,
    },
    /// It contains shared folders. With the user's consent it replaces them.
    Replaces(Vec<FolderId>),
    New,
}

/// Plans sharing the canonical `path` with `instances`.
pub(super) fn plan(records: &[FolderRecord], path: &str, instances: &[InstanceId]) -> Plan {
    if let Some(existing) = records.iter().find(|record| record.folder.path == path) {
        return Plan::Existing(existing.folder.id);
    }
    // Folders shared before this rule existed may overlap; the innermost one is enough.
    let covering = records
        .iter()
        .filter(|record| is_inside(path, &record.folder.path))
        .max_by_key(|record| record.folder.path.len());
    if let Some(covering) = covering {
        let missing: Vec<InstanceId> = instances
            .iter()
            .filter(|instance| !covering.instances.contains(instance))
            .copied()
            .collect();
        return if missing.is_empty() {
            Plan::Covered(covering.folder.id)
        } else {
            Plan::CoveredWithout {
                folder: covering.folder.id,
                missing,
            }
        };
    }
    let inside: Vec<FolderId> = records
        .iter()
        .filter(|record| is_inside(&record.folder.path, path))
        .map(|record| record.folder.id)
        .collect();
    if inside.is_empty() {
        Plan::New
    } else {
        Plan::Replaces(inside)
    }
}

/// The accounts that see `path` once it replaces the folders `replaced`: the requested ones
/// plus everyone who could see a replaced folder.
pub(super) fn merged_access(
    records: &[FolderRecord],
    replaced: &[FolderId],
    instances: &[InstanceId],
) -> Vec<InstanceId> {
    let mut merged: Vec<InstanceId> = records
        .iter()
        .filter(|record| replaced.contains(&record.folder.id))
        .flat_map(|record| record.instances.iter().copied())
        .chain(instances.iter().copied())
        .collect();
    merged.sort();
    merged.dedup();
    merged
}

/// The accounts that only read `path` once it replaces the folders `replaced`: everyone who
/// only read one of them. Replacing never lets an account change what it could only read.
pub(super) fn merged_read_only(records: &[FolderRecord], replaced: &[FolderId]) -> Vec<InstanceId> {
    let mut merged: Vec<InstanceId> = records
        .iter()
        .filter(|record| replaced.contains(&record.folder.id))
        .flat_map(|record| record.read_only.iter().copied())
        .collect();
    merged.sort();
    merged.dedup();
    merged
}

#[cfg(test)]
mod tests {
    use cm_model::{Folder, FolderIdentity};
    use jiff::Timestamp;

    use super::*;

    fn record(path: &str, instances: &[InstanceId]) -> FolderRecord {
        FolderRecord {
            folder: Folder {
                id: FolderId::generate(),
                path: path.to_owned(),
                identity: FolderIdentity {
                    file_id: 1,
                    birth_ns: 1,
                },
                created_at: Timestamp::UNIX_EPOCH,
            },
            instances: instances.to_vec(),
            read_only: Vec::new(),
        }
    }

    #[test]
    fn plans_each_kind_of_overlap() {
        let one = InstanceId::generate();
        let two = InstanceId::generate();
        let records = vec![
            record("/Users/a/work", &[one]),
            record("/Users/a/site/blog", &[one]),
            record("/Users/a/site/shop", &[two]),
            record("/Volumes/Disk/data", &[one, two]),
        ];
        let id = |index: usize| records[index].folder.id;
        let cases: Vec<(&str, Vec<InstanceId>, Plan)> = vec![
            ("/Users/a/work", vec![two], Plan::Existing(id(0))),
            ("/Users/a/work/app", vec![one], Plan::Covered(id(0))),
            ("/Users/a/work/app/src", vec![], Plan::Covered(id(0))),
            (
                "/Users/a/work/app",
                vec![one, two],
                Plan::CoveredWithout {
                    folder: id(0),
                    missing: vec![two],
                },
            ),
            ("/Volumes/Disk/data/x", vec![two], Plan::Covered(id(3))),
            (
                "/Users/a/site",
                vec![one],
                Plan::Replaces(vec![id(1), id(2)]),
            ),
            (
                "/Users/a",
                vec![one],
                Plan::Replaces(vec![id(0), id(1), id(2)]),
            ),
            ("/Users/a/work2", vec![one], Plan::New),
            ("/Users/a/wor", vec![one], Plan::New),
            ("/Users/a/site/blog2", vec![one], Plan::New),
            ("/Users/b/work", vec![one], Plan::New),
            ("/Volumes/Disk", vec![two], Plan::Replaces(vec![id(3)])),
        ];
        for (path, instances, expected) in cases {
            assert_eq!(plan(&records, path, &instances), expected, "{path}");
        }
    }

    #[test]
    fn overlaps_from_before_the_rule_resolve_to_the_innermost_folder() {
        let one = InstanceId::generate();
        let records = vec![
            record("/Users/a/work", &[one]),
            record("/Users/a/work/app", &[one]),
        ];
        assert_eq!(
            plan(&records, "/Users/a/work/app/src", &[one]),
            Plan::Covered(records[1].folder.id)
        );
    }

    #[test]
    fn replacing_merges_everyone_who_could_see_the_replaced_folders() {
        let (one, two, three) = (
            InstanceId::generate(),
            InstanceId::generate(),
            InstanceId::generate(),
        );
        let records = vec![
            record("/Users/a/site/blog", &[one]),
            record("/Users/a/site/shop", &[two, one]),
            record("/Users/a/other", &[three]),
        ];
        let replaced = [records[0].folder.id, records[1].folder.id];
        let mut expected = vec![one, two, three];
        expected.sort();
        assert_eq!(merged_access(&records, &replaced, &[three]), expected);
        let mut expected = vec![one, two];
        expected.sort();
        assert_eq!(merged_access(&records, &replaced, &[]), expected);
    }

    #[test]
    fn replacing_keeps_everyone_who_only_read_a_replaced_folder_reading() {
        let (one, two) = (InstanceId::generate(), InstanceId::generate());
        let mut blog = record("/Users/a/site/blog", &[one, two]);
        blog.read_only = vec![two];
        let mut shop = record("/Users/a/site/shop", &[one]);
        shop.read_only = vec![one];
        let mut other = record("/Users/a/other", &[two]);
        other.read_only = vec![two];
        let records = vec![blog, shop, other];
        let mut expected = vec![one, two];
        expected.sort();
        assert_eq!(
            merged_read_only(&records, &[records[0].folder.id, records[1].folder.id]),
            expected
        );
        assert!(merged_read_only(&records, &[]).is_empty());
    }
}
