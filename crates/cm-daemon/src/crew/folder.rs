//! Which shared folder an account gets to work in a project (owner, 2026-12-02): the innermost
//! one that holds the project's folder, when it is not wider than a folder of the project.
//! Shared folders never overlap (`handlers/folders/plan.rs`), so the project's folder cannot be
//! shared by itself inside a wider one: giving that is the person's own press. An account that
//! may change a wider one already keeps it.

use std::path::{Path, PathBuf};

use cm_model::InstanceId;
use cm_store::FolderRecord;

use crate::mcp::is_within;
use crate::team::folders::folders_holding;

/// What an account needs to change a folder.
#[derive(Debug, PartialEq, Eq)]
pub(super) enum Need<'a> {
    /// Nothing: it may already.
    Nothing,
    /// This one, which is the project's own.
    Give(&'a FolderRecord),
    /// This one, which is wider than the project: only the person gives it.
    Wider(&'a FolderRecord),
    /// No shared folder holds it.
    NotShared,
}

/// A path without Windows' `\\?\` prefix, as folder records keep it.
fn plain(path: &str) -> PathBuf {
    match path.strip_prefix(r"\\?\") {
        Some(rest) if cfg!(windows) && rest.as_bytes().get(1) == Some(&b':') => PathBuf::from(rest),
        _ => PathBuf::from(path),
    }
}

/// What `account` needs to change `place`, a folder of a project whose folders are `project`.
pub(super) fn need<'a>(
    place: &Path,
    project: &[String],
    records: &'a [FolderRecord],
    account: InstanceId,
) -> Need<'a> {
    let holding: Vec<&FolderRecord> = folders_holding(place, records).collect();
    if holding.iter().any(|record| record.can_write(account)) {
        return Need::Nothing;
    }
    let Some(innermost) = holding
        .into_iter()
        .max_by_key(|record| plain(&record.folder.path).components().count())
    else {
        return Need::NotShared;
    };
    let path = plain(&innermost.folder.path);
    if project
        .iter()
        .any(|folder| is_within(&path, &plain(folder)))
    {
        Need::Give(innermost)
    } else {
        Need::Wider(innermost)
    }
}

/// Whether `record` holds one of the project's folders.
pub(super) fn holds_one(record: &FolderRecord, project: &[String]) -> bool {
    let path = plain(&record.folder.path);
    project
        .iter()
        .any(|folder| is_within(&plain(folder), &path))
}

#[cfg(test)]
mod tests {
    use cm_model::{Folder, FolderId, FolderIdentity};

    use super::*;

    fn record(path: &str, instances: &[InstanceId]) -> FolderRecord {
        FolderRecord {
            folder: Folder {
                id: FolderId::generate(),
                path: path.to_owned(),
                identity: FolderIdentity {
                    file_id: 1,
                    birth_ns: 0,
                },
                created_at: jiff::Timestamp::UNIX_EPOCH,
            },
            instances: instances.to_vec(),
            read_only: Vec::new(),
        }
    }

    #[test]
    fn only_a_folder_of_the_projects_is_given_by_itself() {
        let (one, two) = (InstanceId::generate(), InstanceId::generate());
        let project = ["/Users/u/dev/app".to_owned()];
        let place = Path::new("/Users/u/dev/app");
        let own = [
            record("/Users/u/dev/app", &[one]),
            record("/Users/u/other", &[one]),
        ];
        assert_eq!(need(place, &project, &own, one), Need::Nothing);
        assert_eq!(need(place, &project, &own, two), Need::Give(&own[0]));

        let wider = [record("/Users/u/dev", &[one])];
        assert_eq!(need(place, &project, &wider, two), Need::Wider(&wider[0]));
        assert_eq!(
            need(place, &project, &wider, one),
            Need::Nothing,
            "one that has the wider folder keeps it"
        );
        assert_eq!(
            need(Path::new("/Users/u/devtools"), &project, &wider, two),
            Need::NotShared,
            "not a sibling's"
        );

        // The wider folder is the project's too: the person put it there.
        let both = ["/Users/u/dev/app".to_owned(), "/Users/u/dev".to_owned()];
        assert_eq!(need(place, &both, &wider, two), Need::Give(&wider[0]));

        // The repository is around the project's folder.
        let inner = ["/Users/u/dev/app/web".to_owned()];
        assert_eq!(need(place, &inner, &own, two), Need::Wider(&own[0]));
    }

    #[test]
    fn one_that_only_reads_the_folder_needs_it_too() {
        let account = InstanceId::generate();
        let project = ["/Users/u/dev/app".to_owned()];
        let place = Path::new("/Users/u/dev/app");
        let mut records = [record("/Users/u/dev", &[account])];
        records[0].read_only = vec![account];
        assert_eq!(
            need(place, &project, &records, account),
            Need::Wider(&records[0])
        );
        // Folders shared before overlaps were refused: the innermost is enough.
        let nested = [record("/Users/u/dev", &[]), record("/Users/u/dev/app", &[])];
        assert_eq!(
            need(place, &project, &nested, account),
            Need::Give(&nested[1])
        );
    }
}
