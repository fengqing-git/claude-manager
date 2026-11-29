//! Deciding what a sync changes, from the two listings.

use std::collections::{HashMap, HashSet};

use crate::transfer::glob::Excludes;
use crate::transfer::local_io::is_temp_name;
use crate::transfer::safe_fs::{Entry, Kind};

#[derive(Debug, Default)]
pub(crate) struct Plan {
    /// Source files that differ and folders the destination lacks.
    pub(crate) copy: Vec<Entry>,
    /// Destination entries the source does not have: files, then folders deepest first.
    pub(crate) delete: Vec<Entry>,
    pub(crate) unchanged: u64,
    pub(crate) bytes: u64,
}

impl Plan {
    pub(crate) fn copied_files(&self) -> u64 {
        self.copy
            .iter()
            .filter(|entry| entry.kind == Kind::File)
            .count() as u64
    }

    /// Up to `limit` lines such as `"copy a/b.txt"`, `"delete c"`.
    pub(crate) fn describe(&self, limit: usize) -> Vec<String> {
        self.copy
            .iter()
            .filter(|entry| entry.kind == Kind::File)
            .map(|entry| format!("copy {}", entry.path))
            .chain(
                self.copy
                    .iter()
                    .filter(|entry| entry.kind == Kind::Dir)
                    .map(|entry| format!("create {}/", entry.path)),
            )
            .chain(
                self.delete
                    .iter()
                    .map(|entry| format!("delete {}", entry.path)),
            )
            .take(limit)
            .collect()
    }
}

/// `is_same(source, destination)` decides for two files of the same path.
pub(crate) fn plan(
    source: Vec<Entry>,
    destination: Vec<Entry>,
    excludes: &Excludes,
    delete: bool,
    is_same: impl Fn(&Entry, &Entry) -> bool,
) -> Result<Plan, String> {
    let wanted = |entry: &Entry| {
        matches!(entry.kind, Kind::File | Kind::Dir)
            && !is_temp_name(entry.path.rsplit('/').next().unwrap_or(""))
            && !excludes.excludes(&entry.path, entry.kind == Kind::Dir)
    };
    // A destination that ignores case (Windows, the Mac's own disk) holds `Readme.md` and
    // `README.md` as one file: deleting the old name would delete what was just copied.
    let in_source: HashSet<String> = source.iter().map(|entry| folded(&entry.path)).collect();
    let source: Vec<Entry> = source.into_iter().filter(|entry| wanted(entry)).collect();
    let mut existing: HashMap<String, Entry> = destination
        .into_iter()
        .filter(|entry| !excludes.excludes(&entry.path, entry.kind == Kind::Dir))
        .map(|entry| (entry.path.clone(), entry))
        .collect();
    let mut plan = Plan::default();
    for entry in source {
        match existing.remove(&entry.path) {
            None => {
                if entry.kind == Kind::File {
                    plan.bytes += entry.size;
                }
                plan.copy.push(entry);
            }
            Some(there) if there.kind != entry.kind => {
                return Err(format!(
                    "{} is a {} on one side and a {} on the other",
                    entry.path,
                    describe(entry.kind),
                    describe(there.kind)
                ));
            }
            Some(_) if entry.kind == Kind::Dir => {}
            Some(there) if is_same(&entry, &there) => plan.unchanged += 1,
            Some(_) => {
                plan.bytes += entry.size;
                plan.copy.push(entry);
            }
        }
    }
    if delete {
        let mut extra: Vec<Entry> = existing
            .into_values()
            .filter(|entry| {
                !is_temp_name(entry.path.rsplit('/').next().unwrap_or(""))
                    && !in_source.contains(&folded(&entry.path))
            })
            .collect();
        // Files before folders, deepest paths first, so every folder is empty when removed.
        extra.sort_by(|a, b| {
            (a.kind == Kind::Dir)
                .cmp(&(b.kind == Kind::Dir))
                .then_with(|| {
                    b.path
                        .matches('/')
                        .count()
                        .cmp(&a.path.matches('/').count())
                })
                .then_with(|| b.path.cmp(&a.path))
        });
        // Contents of a removed folder go too, even if listed under it only implicitly.
        plan.delete = extra;
    }
    plan.copy.sort_by(|a, b| a.path.cmp(&b.path));
    Ok(plan)
}

/// `path` with case folded the way case-insensitive file systems roughly do (`ß` and `SS`,
/// `ſ` and `s` alike), erring towards treating names as the same.
fn folded(path: &str) -> String {
    path.to_uppercase().to_lowercase()
}

fn describe(kind: Kind) -> &'static str {
    match kind {
        Kind::File => "file",
        Kind::Dir => "folder",
        Kind::Symlink => "link",
        Kind::Other => "special file",
    }
}

/// Size and modification time (whole seconds) agree.
pub(crate) fn same_size_and_time(source: &Entry, destination: &Entry) -> bool {
    source.size == destination.size && source.mtime == destination.mtime
}

#[cfg(test)]
mod tests {
    use super::*;

    fn file(path: &str, size: u64, mtime: i64) -> Entry {
        Entry {
            path: path.to_owned(),
            kind: Kind::File,
            size,
            mtime,
            mode: 0o644,
        }
    }

    fn folder(path: &str) -> Entry {
        Entry {
            path: path.to_owned(),
            kind: Kind::Dir,
            size: 0,
            mtime: 0,
            mode: 0o755,
        }
    }

    #[test]
    fn copies_changed_and_new_files_and_deletes_extras() {
        let source = vec![
            folder("d"),
            file("d/same", 1, 10),
            file("d/changed", 2, 20),
            file("new", 3, 30),
            file("skip.log", 9, 9),
        ];
        let destination = vec![
            folder("d"),
            file("d/same", 1, 10),
            file("d/changed", 2, 21),
            folder("old"),
            file("old/x", 1, 1),
            file("kept.log", 1, 1),
            file("d/f.cm-part-0123456789abcdef", 1, 1),
        ];
        let excludes = Excludes::new(&["*.log".to_owned()]);
        let plan = plan(source, destination, &excludes, true, same_size_and_time).unwrap();
        let copied: Vec<&str> = plan.copy.iter().map(|entry| entry.path.as_str()).collect();
        assert_eq!(copied, ["d/changed", "new"]);
        assert_eq!(plan.unchanged, 1);
        assert_eq!(plan.bytes, 5);
        let deleted: Vec<&str> = plan
            .delete
            .iter()
            .map(|entry| entry.path.as_str())
            .collect();
        assert_eq!(deleted, ["old/x", "old"]);
        assert_eq!(plan.describe(10)[0], "copy d/changed");
    }

    #[test]
    fn keeps_extras_without_delete_and_refuses_type_conflicts() {
        let plan = plan(
            vec![file("a", 1, 1)],
            vec![file("b", 1, 1)],
            &Excludes::new(&[]),
            false,
            same_size_and_time,
        )
        .unwrap();
        assert!(plan.delete.is_empty());
        assert!(
            super::plan(
                vec![file("a", 1, 1)],
                vec![folder("a")],
                &Excludes::new(&[]),
                false,
                same_size_and_time
            )
            .is_err()
        );
    }

    fn paths(entries: &[Entry]) -> Vec<&str> {
        entries.iter().map(|entry| entry.path.as_str()).collect()
    }

    #[test]
    fn never_deletes_a_name_the_source_has_in_another_case() {
        // Renamed here, then synced up to a Windows server.
        let up = plan(
            vec![
                folder("docs"),
                file("docs/Readme.md", 5, 50),
                file("Straße", 1, 1),
            ],
            vec![
                folder("Docs"),
                file("Docs/README.md", 4, 40),
                file("STRASSE", 1, 1),
                file("gone", 1, 1),
            ],
            &Excludes::new(&[]),
            true,
            same_size_and_time,
        )
        .unwrap();
        assert_eq!(paths(&up.copy), ["Straße", "docs", "docs/Readme.md"]);
        assert_eq!(paths(&up.delete), ["gone"]);

        // Renamed on the server, then synced down to the Mac's case-insensitive disk; an
        // excluded source name is not deleted either.
        let down = plan(
            vec![file("Makefile", 1, 1), file("Notes.LOG", 1, 1)],
            vec![
                file("makefile", 1, 1),
                file("notes.log", 1, 1),
                file("stale", 1, 1),
            ],
            &Excludes::new(&["*.LOG".to_owned()]),
            true,
            same_size_and_time,
        )
        .unwrap();
        assert_eq!(paths(&down.copy), ["Makefile"]);
        assert_eq!(paths(&down.delete), ["stale"]);
    }
}
