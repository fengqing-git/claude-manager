//! Claude Manager's own folders inside a shared one, which Linux never sees. Which folders
//! those are is fixed when a VM starts, so a folder around a newly listed one waits for the
//! next boot.

use std::path::{Path, PathBuf};

/// Whether a Linux that hides only `hidden` would see one of `protected` inside `folder`.
pub(crate) fn would_show(folder: &Path, protected: &[PathBuf], hidden: &[PathBuf]) -> bool {
    let rules = |folders: Vec<PathBuf>| cm_platform::FolderRules::new(PathBuf::new(), folders);
    let hidden = rules(hidden.to_vec());
    let in_sight = protected
        .iter()
        .filter(|path| hidden.protected_holding(path).is_none())
        .cloned()
        .collect();
    rules(in_sight).contains_protected(folder)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[cfg(unix)]
    const DISKS: &str = "/Volumes/Disk/Claude Manager Linux";
    #[cfg(windows)]
    const DISKS: &str = r"D:\Work\Claude Manager Linux";
    #[cfg(unix)]
    const DATA: &str = "/Users/me/Library/Application Support/app";
    #[cfg(windows)]
    const DATA: &str = r"C:\Users\me\AppData\Local\app";

    fn paths(paths: &[&str]) -> Vec<PathBuf> {
        paths.iter().map(PathBuf::from).collect()
    }

    #[test]
    fn a_folder_around_one_that_is_not_hidden_would_show_it() {
        let protected = paths(&[DATA, DISKS]);
        let around = Path::new(DISKS).parent().unwrap();
        for folder in around.ancestors() {
            assert!(
                would_show(folder, &protected, &paths(&[DATA])),
                "{}",
                folder.display()
            );
        }
        assert!(!would_show(
            &around.join("project"),
            &protected,
            &paths(&[DATA])
        ));
        assert!(!would_show(around, &protected, &protected));
    }

    #[test]
    fn a_folder_inside_a_hidden_one_never_shows() {
        let inside = Path::new(DATA).join("disks").to_str().unwrap().to_owned();
        let around = Path::new(DATA).parent().unwrap();
        assert!(!would_show(
            around,
            &paths(&[DATA, &inside]),
            &paths(&[DATA])
        ));
    }

    #[test]
    fn letter_case_does_not_matter() {
        let folder = Path::new(DISKS)
            .parent()
            .unwrap()
            .to_str()
            .unwrap()
            .to_uppercase();
        assert!(would_show(Path::new(&folder), &paths(&[DISKS]), &[]));
        assert!(!would_show(
            Path::new(&folder),
            &paths(&[DISKS]),
            &paths(&[&DISKS.to_lowercase()])
        ));
    }
}
