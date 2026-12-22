//! Claude Desktop's "Open in other apps" and "Show in file manager", for files in the folders
//! this account shares: Linux names the file by its Linux path; this computer maps it back,
//! checks that it really is in a shared folder (links resolved, so none leads out), and opens
//! it with its default app or shows it in Finder or File Explorer. Nothing that runs is ever
//! opened: an app, a script or an executable is shown instead. Nor does anything open in this
//! computer's web browser: a web page goes to the account's own, and so does what a browser is
//! the default app for, when Google Chrome can show it. Paths never reach the log.

#[cfg(target_os = "macos")]
mod macos;
#[cfg(windows)]
mod windows;

use std::path::{Path, PathBuf};

#[cfg(target_os = "macos")]
use self::macos::opens_in_browser;
#[cfg(windows)]
use self::windows::opens_in_browser;
use super::files::Shares;

/// What becomes of a file.
#[derive(Debug, PartialEq, Eq)]
pub(super) enum Opening {
    /// Its default app on this computer opens it.
    Open(PathBuf),
    /// The account's own Google Chrome does.
    Browse(PathBuf),
    /// Finder or File Explorer shows where it is.
    Reveal(PathBuf),
}

impl Opening {
    pub(super) fn kind(&self) -> &'static str {
        match self {
            Self::Open(_) => "open",
            Self::Browse(_) => "browse",
            Self::Reveal(_) => "reveal",
        }
    }
}

/// Kinds of files that run something when opened, or point somewhere else.
const RUNS: &[&str] = &[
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
    "website",
    "webloc",
    "inetloc",
    "fileloc",
    "ftploc",
    "afploc",
    "mailloc",
];

/// Web pages, whatever their default app is.
const PAGES: &[&str] = &[
    "html", "htm", "shtml", "shtm", "xhtml", "xht", "mhtml", "mht",
];

/// What else Google Chrome shows by itself.
const CHROME_SHOWS: &[&str] = &[
    "pdf", "svg", "xml", "json", "txt", "png", "jpg", "jpeg", "gif", "webp", "avif", "bmp", "ico",
    "mp4", "webm", "mp3", "wav", "ogg",
];

/// The host file a Linux path names, if it exists inside a shared folder; blocking. The reason
/// is fixed text.
pub(super) fn decide(linux: &str, reveal: bool, shares: &Shares) -> Result<Opening, &'static str> {
    decide_with(linux, reveal, shares, opens_in_browser)
}

/// `opens_in_browser` tells whether a file's default app is a web browser.
fn decide_with(
    linux: &str,
    reveal: bool,
    shares: &Shares,
    opens_in_browser: impl Fn(&Path) -> bool,
) -> Result<Opening, &'static str> {
    let host = cm_model::host_path(linux).ok_or("not a path this computer shares")?;
    let resolved = std::fs::canonicalize(&host).map_err(|_| "no such file")?;
    if !shares.contains(&resolved) {
        return Err("outside the shared folders");
    }
    let resolved = plain(resolved);
    if reveal || is_one_of(&resolved, RUNS) {
        return Ok(Opening::Reveal(resolved));
    }
    if resolved.is_dir() {
        return Ok(Opening::Open(resolved));
    }
    // Before the executable bit, which some external drives give every file: a page does not
    // run on this computer.
    if is_one_of(&resolved, PAGES) {
        return Ok(Opening::Browse(resolved));
    }
    if is_executable(&resolved) {
        return Ok(Opening::Reveal(resolved));
    }
    if !opens_in_browser(&resolved) {
        return Ok(Opening::Open(resolved));
    }
    Ok(if is_one_of(&resolved, CHROME_SHOWS) {
        Opening::Browse(resolved)
    } else {
        Opening::Reveal(resolved)
    })
}

fn is_one_of(path: &Path, extensions: &[&str]) -> bool {
    path.extension()
        .map(|extension| extension.to_string_lossy().to_ascii_lowercase())
        .is_some_and(|extension| extensions.contains(&extension.as_str()))
}

#[cfg(unix)]
fn is_executable(file: &Path) -> bool {
    use std::os::unix::fs::PermissionsExt as _;
    std::fs::metadata(file).is_ok_and(|metadata| metadata.permissions().mode() & 0o111 != 0)
}

/// Windows tells what runs by its extension.
#[cfg(not(unix))]
fn is_executable(_file: &Path) -> bool {
    false
}

/// Elsewhere there is nobody to ask, so nothing opens on this computer.
#[cfg(not(any(target_os = "macos", windows)))]
fn opens_in_browser(_file: &Path) -> bool {
    true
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

    /// Whatever this computer's default apps are, none is a browser.
    fn decide(linux: &str, reveal: bool, shares: &Shares) -> Result<Opening, &'static str> {
        decide_with(linux, reveal, shares, |_| false)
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
        std::fs::write(folder.path().join("secret.html"), b"s").unwrap();
        std::os::unix::fs::symlink(folder.path().join("secret.html"), shared.join("link.html"))
            .unwrap();
        for name in ["link.txt", "link.html"] {
            let link = format!("{}/{name}", linux(&shared));
            assert!(decide(&link, false, &shares(&[&shared])).is_err(), "{name}");
        }
    }

    #[test]
    fn web_pages_go_to_the_accounts_own_chrome() {
        let folder = tempfile::tempdir().unwrap();
        let shared = folder.path().join("shared");
        std::fs::create_dir_all(shared.join("site.html")).unwrap();
        let pages = ["index.html", "a b.HTM", "note.xhtml", "mail.mht"];
        for name in pages {
            std::fs::write(shared.join(name), b"x").unwrap();
            // As on an external drive without permissions.
            #[cfg(unix)]
            {
                use std::os::unix::fs::PermissionsExt as _;
                let all = std::fs::Permissions::from_mode(0o777);
                std::fs::set_permissions(shared.join(name), all).unwrap();
            }
        }
        std::fs::write(folder.path().join("private.html"), b"x").unwrap();
        let shares = shares(&[&shared]);
        for name in pages {
            let page = linux(&shared.join(name));
            for is_browser in [true, false] {
                let decided = decide_with(&page, false, &shares, |_| is_browser);
                assert!(matches!(decided, Ok(Opening::Browse(_))), "{name}");
            }
            let shown = decide(&page, true, &shares);
            assert!(matches!(shown, Ok(Opening::Reveal(_))), "{name}");
        }
        assert!(
            matches!(
                decide(&linux(&shared.join("site.html")), false, &shares),
                Ok(Opening::Open(_))
            ),
            "a folder"
        );
        let index = linux(&shared.join("index.html"));
        for refused in [
            linux(&folder.path().join("private.html")),
            index.replace("index", "gone"),
            index.replace("index.html", "../private.html"),
            format!("file://{index}"),
            format!("file://server{index}"),
        ] {
            assert!(decide(&refused, false, &shares).is_err(), "{refused}");
        }
    }

    #[test]
    fn nothing_opens_in_this_computers_browser() {
        let folder = tempfile::tempdir().unwrap();
        let shared = folder.path().join("shared");
        std::fs::create_dir_all(&shared).unwrap();
        let shares = shares(&[&shared]);
        for (name, kind) in [
            ("a.pdf", "browse"),
            ("b.SVG", "browse"),
            ("c.json", "browse"),
            ("d.docx", "reveal"),
            ("e.webarchive", "reveal"),
            ("no extension", "reveal"),
        ] {
            std::fs::write(shared.join(name), b"x").unwrap();
            let file = linux(&shared.join(name));
            let in_browser = decide_with(&file, false, &shares, |_| true).unwrap();
            assert_eq!(in_browser.kind(), kind, "{name}");
            let in_an_app = decide(&file, false, &shares).unwrap();
            assert_eq!(in_an_app.kind(), "open", "{name}");
        }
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
            "go.URL",
            "go.webloc",
            "go.inetloc",
            "go.website",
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
            "go.URL",
            "go.webloc",
            "go.inetloc",
            "go.website",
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
