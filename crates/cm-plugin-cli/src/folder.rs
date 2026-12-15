//! The files of a plugin's folder as the store sees them: what goes into a source zip, what is
//! left out (build output, downloaded dependencies, hidden files) and what cannot be sent at all.

use std::fs;
use std::io;
use std::path::{Path, PathBuf};

/// Folders of build output and downloaded dependencies, at any depth and in any case.
pub const OUTPUT_FOLDERS: [&str; 2] = ["target", "node_modules"];
/// Compiled code, in any case: never part of a source.
pub const COMPILED_EXTENSIONS: [&str; 6] = ["wasm", "cwasm", "so", "dylib", "dll", "exe"];
/// A zip entry's name: at most this many bytes in all and per name.
pub const MAX_ENTRY_PATH: usize = 1024;
pub const MAX_ENTRY_NAME: usize = 255;
/// The source zip's limits: what an upload may hold.
pub const MAX_SOURCE_FILES: usize = 5000;
pub const MAX_SOURCE_UNPACKED: u64 = 100 * 1024 * 1024;
pub const MAX_SOURCE_ZIP: u64 = 20 * 1024 * 1024;

/// A file of the folder, by its path in a zip (`/` between names).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct File {
    pub path: String,
    pub size: u64,
}

/// What the folder holds.
#[derive(Debug, Default)]
pub struct Listing {
    /// The files of the source, sorted by the bytes of their paths.
    pub files: Vec<File>,
    /// Left out of the source: hidden files and folders, as found (a folder once).
    pub hidden: Vec<String>,
    /// Left out of the source: build output, dependencies and compiled files.
    pub output: Vec<String>,
    /// Cannot be part of a source: links, special files and names a zip cannot carry.
    pub refused: Vec<Refused>,
    /// Files whose names look like they hold secrets ([`is_secret`]), hidden or not, outside
    /// hidden and output folders: a source is never sent while they are there.
    pub secrets: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Refused {
    pub path: String,
    pub why: RefusedWhy,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RefusedWhy {
    Link,
    Special,
    /// Not UTF-8, too long, or a backslash or control character in it.
    Name,
}

impl Listing {
    pub fn has_file(&self, path: &str) -> bool {
        self.files
            .binary_search_by(|file| file.path.as_bytes().cmp(path.as_bytes()))
            .is_ok()
    }

    pub fn unpacked(&self) -> u64 {
        self.files.iter().map(|file| file.size).sum()
    }
}

/// Whether a name is build output or compiled code rather than source.
pub fn is_output(name: &str, folder: bool) -> bool {
    if folder {
        OUTPUT_FOLDERS
            .iter()
            .any(|output| name.eq_ignore_ascii_case(output))
    } else {
        name.rsplit_once('.').is_some_and(|(_, extension)| {
            COMPILED_EXTENSIONS
                .iter()
                .any(|compiled| extension.eq_ignore_ascii_case(compiled))
        })
    }
}

pub fn is_hidden(name: &str) -> bool {
    name.starts_with('.')
}

/// Whether a file's name looks like it holds a secret: `.env` and `.env.*`, `*.pem`, `*.key`,
/// SSH keys (`id_rsa`, `id_ed25519.pub`, not `id_map.rs`), `.npmrc` and `.netrc`.
pub fn is_secret(name: &str) -> bool {
    let name = name.to_ascii_lowercase();
    let is_env = name == ".env" || name.starts_with(".env.");
    let is_key = name.ends_with(".pem") || name.ends_with(".key");
    let is_ssh_key = name.strip_prefix("id_").is_some_and(|rest| {
        !rest.is_empty()
            && rest
                .rsplit_once('.')
                .is_none_or(|(_, extension)| extension == "pub")
    });
    is_env || is_key || is_ssh_key || name == ".npmrc" || name == ".netrc"
}

/// Whether `path` can name an entry of a zip the store reads: a relative UTF-8 path without
/// backslashes, control characters, empty, `.` or `..` names, within the length limits.
pub fn is_entry_path(path: &str) -> bool {
    !path.is_empty()
        && path.len() <= MAX_ENTRY_PATH
        && !path.chars().any(|c| c == '\\' || c.is_control())
        && path
            .split('/')
            .all(|name| !matches!(name, "" | "." | "..") && name.len() <= MAX_ENTRY_NAME)
}

/// Lists the folder; `skip` names folders (as `root` joined with their path) that are not
/// looked into at all, such as the folder cm-plugin writes its own output in.
pub fn list(root: &Path, skip: &[PathBuf]) -> io::Result<Listing> {
    let mut listing = Listing::default();
    walk(root, "", skip, &mut listing)?;
    listing
        .files
        .sort_unstable_by(|one, other| one.path.as_bytes().cmp(other.path.as_bytes()));
    listing.hidden.sort_unstable();
    listing.output.sort_unstable();
    listing.secrets.sort_unstable();
    Ok(listing)
}

fn walk(dir: &Path, prefix: &str, skip: &[PathBuf], listing: &mut Listing) -> io::Result<()> {
    let mut entries: Vec<fs::DirEntry> = fs::read_dir(dir)?.collect::<io::Result<_>>()?;
    entries.sort_by_key(fs::DirEntry::file_name);
    for entry in entries {
        let os_name = entry.file_name();
        let full = entry.path();
        if skip.contains(&full) {
            continue;
        }
        let Some(name) = os_name.to_str() else {
            listing.refused.push(Refused {
                path: format!("{prefix}{}", os_name.to_string_lossy()),
                why: RefusedWhy::Name,
            });
            continue;
        };
        let path = format!("{prefix}{name}");
        let kind = entry.file_type()?;
        if !kind.is_dir() && is_secret(name) {
            listing.secrets.push(path.clone());
        }
        if is_hidden(name) {
            listing.hidden.push(path);
            continue;
        }
        if kind.is_symlink() {
            listing.refused.push(Refused {
                path,
                why: RefusedWhy::Link,
            });
        } else if kind.is_dir() {
            if is_output(name, true) {
                listing.output.push(format!("{path}/"));
            } else {
                walk(&full, &format!("{path}/"), skip, listing)?;
            }
        } else if !kind.is_file() {
            listing.refused.push(Refused {
                path,
                why: RefusedWhy::Special,
            });
        } else if is_output(name, false) {
            listing.output.push(path);
        } else if !is_entry_path(&path) {
            listing.refused.push(Refused {
                path,
                why: RefusedWhy::Name,
            });
        } else {
            let size = entry.metadata()?.len();
            listing.files.push(File { path, size });
        }
    }
    Ok(())
}

/// The path of a file of the folder on disk.
pub fn on_disk(root: &Path, path: &str) -> PathBuf {
    path.split('/')
        .fold(root.to_path_buf(), |full, name| full.join(name))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn output_and_compiled_names() {
        assert!(is_output("target", true) && is_output("Node_Modules", true));
        assert!(!is_output("target", false) && !is_output("targets", true));
        assert!(is_output("plugin.wasm", false) && is_output("x.DLL", false));
        assert!(!is_output("wasm", false) && !is_output("a.wasm.txt", false));
    }

    #[test]
    fn entry_paths() {
        assert!(is_entry_path("src/main.rs") && is_entry_path("docs/說明.md"));
        for bad in [
            "",
            "a//b",
            "./a",
            "a/../b",
            "a\\b",
            "a\tb",
            &"a".repeat(256),
        ] {
            assert!(!is_entry_path(bad), "{bad:?}");
        }
    }

    #[test]
    fn lists_the_source_and_what_it_leaves_out() {
        let dir = tempfile::tempdir().expect("dir");
        let root = dir.path();
        for (path, content) in [
            ("cm-plugin.json", "{}"),
            ("src/lib.rs", "fn f() {}"),
            ("target/x/y.rlib", ""),
            ("a/node_modules/m/index.js", ""),
            ("plugin.wasm", "x"),
            (".git/HEAD", ""),
            ("src/.DS_Store", ""),
            (".npmrc", ""),
            ("Cargo.lock", ""),
        ] {
            let full = on_disk(root, path);
            fs::create_dir_all(full.parent().expect("parent")).expect("dirs");
            fs::write(full, content).expect("write");
        }
        let listing = list(root, &[]).expect("list");
        let paths: Vec<&str> = listing.files.iter().map(|f| f.path.as_str()).collect();
        assert_eq!(paths, ["Cargo.lock", "cm-plugin.json", "src/lib.rs"]);
        assert_eq!(listing.hidden, [".git", ".npmrc", "src/.DS_Store"]);
        assert_eq!(
            listing.output,
            ["a/node_modules/", "plugin.wasm", "target/"]
        );
        assert!(listing.has_file("src/lib.rs") && !listing.has_file("src"));
        assert_eq!(listing.unpacked(), 11);
        let skipped = list(root, &[root.join("src")]).expect("list");
        assert!(!skipped.has_file("src/lib.rs"));
    }

    #[test]
    fn secret_names() {
        for secret in [
            ".env",
            ".env.local",
            ".ENV.production",
            "server.pem",
            "tls.KEY",
            "id_rsa",
            "id_ed25519.pub",
            ".npmrc",
            ".netrc",
        ] {
            assert!(is_secret(secret), "{secret}");
        }
        for plain in [
            "env.rs",
            "id_map.rs",
            "id_",
            "keys.json",
            "monkey",
            ".envrc",
            "npmrc",
        ] {
            assert!(!is_secret(plain), "{plain}");
        }
    }

    #[test]
    fn secrets_are_found_outside_hidden_and_output_folders() {
        let dir = tempfile::tempdir().expect("dir");
        let root = dir.path();
        for path in [
            ".env",
            "src/certs/server.pem",
            "keys/id_ed25519",
            ".git/id_rsa",
            "target/x.key",
            "node_modules/m/test.pem",
            "src/id_map.rs",
        ] {
            let full = on_disk(root, path);
            fs::create_dir_all(full.parent().expect("parent")).expect("dirs");
            fs::write(full, "x").expect("write");
        }
        let listing = list(root, &[]).expect("list");
        assert_eq!(
            listing.secrets,
            [".env", "keys/id_ed25519", "src/certs/server.pem"]
        );
    }

    #[cfg(unix)]
    #[test]
    fn links_are_refused() {
        let dir = tempfile::tempdir().expect("dir");
        fs::write(dir.path().join("real.txt"), "x").expect("write");
        std::os::unix::fs::symlink("real.txt", dir.path().join("link.txt")).expect("link");
        let listing = list(dir.path(), &[]).expect("list");
        assert_eq!(
            listing.refused,
            [Refused {
                path: "link.txt".to_owned(),
                why: RefusedWhy::Link
            }]
        );
    }
}
