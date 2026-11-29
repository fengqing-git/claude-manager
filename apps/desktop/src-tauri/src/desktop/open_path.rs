//! Claude Desktop's "Open in other apps" and "Show in file manager", for files in the folders
//! this account shares: Linux names the file by its Linux path; this computer maps it back,
//! checks that it really is in a shared folder (links resolved, so none leads out), and opens
//! it with its default app or shows it in Finder or File Explorer. Nothing that runs is ever
//! opened: an app, a script or an executable is shown instead. Paths never reach the log.

use std::path::{Path, PathBuf};

use super::files::Shares;

/// What this computer does with a file.
#[derive(Debug, PartialEq, Eq)]
pub(super) enum Opening {
    Open(PathBuf),
    Reveal(PathBuf),
}

impl Opening {
    pub(super) fn kind(&self) -> &'static str {
        match self {
            Self::Open(_) => "open",
            Self::Reveal(_) => "reveal",
        }
    }
}

/// Kinds of files that run something when opened, or point somewhere else.
const RUNS: [&str; 39] = [
    "app",
    "command",
    "sh",
    "bash",
    "zsh",
    "csh",
    "ksh",
    "fish",
    "tool",
    "terminal",
    "scpt",
    "scptd",
    "applescript",
    "workflow",
    "action",
    "pkg",
    "mpkg",
    "jar",
    "exe",
    "com",
    "bat",
    "cmd",
    "ps1",
    "psm1",
    "lnk",
    "vbs",
    "vbe",
    "js",
    "jse",
    "wsf",
    "wsh",
    "msi",
    "msc",
    "scr",
    "pif",
    "cpl",
    "hta",
    "reg",
    "url",
];

/// The host file a Linux path names, if it exists inside a shared folder; blocking. The reason
/// is fixed text.
pub(super) fn decide(linux: &str, reveal: bool, shares: &Shares) -> Result<Opening, &'static str> {
    let host = cm_model::host_path(linux).ok_or("not a path this computer shares")?;
    let resolved = std::fs::canonicalize(&host).map_err(|_| "no such file")?;
    if !shares.contains(&resolved) {
        return Err("outside the shared folders");
    }
    let resolved = plain(resolved);
    if reveal || runs(&resolved) {
        return Ok(Opening::Reveal(resolved));
    }
    Ok(Opening::Open(resolved))
}

/// An app bundle, a script, a shortcut or an executable file.
fn runs(path: &Path) -> bool {
    let extension = path
        .extension()
        .map(|extension| extension.to_string_lossy().to_ascii_lowercase());
    if extension.is_some_and(|extension| RUNS.contains(&extension.as_str())) {
        return true;
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt as _;
        if let Ok(metadata) = std::fs::metadata(path)
            && metadata.is_file()
            && metadata.permissions().mode() & 0o111 != 0
        {
            return true;
        }
    }
    false
}

/// Without Windows' `\\?\` prefix, which apps opening the file may not take.
fn plain(path: PathBuf) -> PathBuf {
    #[cfg(windows)]
    if let Some(text) = path.to_str()
        && let Some(rest) = text.strip_prefix(r"\\?\")
        && rest.as_bytes().get(1) == Some(&b':')
    {
        return PathBuf::from(rest);
    }
    path
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::desktop::files::tests::shares;

    fn linux(path: &Path) -> String {
        cm_model::guest_path(&std::fs::canonicalize(path).unwrap()).unwrap()
    }

    #[test]
    fn opens_only_existing_files_inside_shared_folders() {
        let folder = tempfile::tempdir().unwrap();
        let shared = folder.path().join("shared");
        std::fs::create_dir_all(shared.join("docs")).unwrap();
        std::fs::write(shared.join("docs/a.pdf"), b"pdf").unwrap();
        std::fs::write(folder.path().join("private.pdf"), b"no").unwrap();
        let shares = shares(&[&shared]);
        let file = std::fs::canonicalize(shared.join("docs/a.pdf")).unwrap();
        assert_eq!(
            decide(&linux(&shared.join("docs/a.pdf")), false, &shares),
            Ok(Opening::Open(file.clone()))
        );
        assert_eq!(
            decide(&linux(&shared.join("docs/a.pdf")), true, &shares),
            Ok(Opening::Reveal(file))
        );
        let docs = std::fs::canonicalize(shared.join("docs")).unwrap();
        assert_eq!(
            decide(&linux(&shared.join("docs")), false, &shares),
            Ok(Opening::Open(docs.clone()))
        );
        assert_eq!(
            decide(&linux(&shared.join("docs")), true, &shares),
            Ok(Opening::Reveal(docs)),
            "\"Show in file manager\" on a folder shows the folder itself"
        );
        assert!(decide(&linux(&folder.path().join("private.pdf")), false, &shares).is_err());
        assert!(decide("/no/such/file", false, &shares).is_err());
        assert!(decide("relative/a.pdf", false, &shares).is_err());
        assert!(
            decide(
                &linux(&shared.join("docs/a.pdf")),
                false,
                &Shares::default()
            )
            .is_err(),
            "without shared folders (no daemon), nothing"
        );
    }

    #[test]
    fn shows_files_with_names_a_file_manager_link_carries() {
        let folder = tempfile::tempdir().unwrap();
        let shared = folder.path().join("shared");
        std::fs::create_dir_all(&shared).unwrap();
        let name = "報告 100% #1.xlsx";
        std::fs::write(shared.join(name), b"x").unwrap();
        let file = std::fs::canonicalize(shared.join(name)).unwrap();
        assert_eq!(
            decide(&linux(&shared.join(name)), true, &shares(&[&shared])),
            Ok(Opening::Reveal(file))
        );
    }

    #[cfg(windows)]
    #[test]
    fn hands_the_file_manager_a_plain_drive_path() {
        assert_eq!(
            plain(PathBuf::from(r"\\?\C:\Users\me\a.xlsx")),
            PathBuf::from(r"C:\Users\me\a.xlsx")
        );
        assert_eq!(
            plain(PathBuf::from(r"\\?\UNC\server\share\a.xlsx")),
            PathBuf::from(r"\\?\UNC\server\share\a.xlsx"),
            "a network path keeps its prefix"
        );
    }

    #[cfg(unix)]
    #[test]
    fn follows_no_link_out_of_a_shared_folder() {
        let folder = tempfile::tempdir().unwrap();
        let shared = folder.path().join("shared");
        std::fs::create_dir_all(&shared).unwrap();
        std::fs::write(folder.path().join("secret.txt"), b"s").unwrap();
        std::os::unix::fs::symlink(folder.path().join("secret.txt"), shared.join("link.txt"))
            .unwrap();
        let link = format!("{}/link.txt", linux(&shared));
        assert!(decide(&link, false, &shares(&[&shared])).is_err());
    }

    #[test]
    fn shows_what_would_run_instead_of_opening_it() {
        let folder = tempfile::tempdir().unwrap();
        let shared = folder.path().join("shared");
        std::fs::create_dir_all(shared.join("Tool.app/Contents")).unwrap();
        for name in [
            "run.command",
            "setup.EXE",
            "x.ps1",
            "s.scpt",
            "go.lnk",
            "note.txt",
        ] {
            std::fs::write(shared.join(name), b"x").unwrap();
        }
        let shares = shares(&[&shared]);
        for name in [
            "Tool.app",
            "run.command",
            "setup.EXE",
            "x.ps1",
            "s.scpt",
            "go.lnk",
        ] {
            let decided = decide(&linux(&shared.join(name)), false, &shares).unwrap();
            assert!(matches!(decided, Opening::Reveal(_)), "{name}");
        }
        assert!(matches!(
            decide(&linux(&shared.join("note.txt")), false, &shares),
            Ok(Opening::Open(_))
        ));
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt as _;
            std::fs::write(shared.join("tool"), b"#!/bin/sh").unwrap();
            std::fs::set_permissions(shared.join("tool"), std::fs::Permissions::from_mode(0o755))
                .unwrap();
            assert!(matches!(
                decide(&linux(&shared.join("tool")), false, &shares),
                Ok(Opening::Reveal(_))
            ));
        }
    }
}
