//! Where the files a compiler names are for the people who wrote them. Builds work on a staged
//! copy of the source, which with `--sdk` holds the SDK in `cm-sdk/`, and Rust writes that copy
//! under a fixed name (`/cm-plugin/source`); a diagnostic names the file in the plugin's folder
//! instead, or in the SDK's.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use crate::sdk;
use crate::stage::{Content, Staged};

#[derive(Debug, Clone, Default)]
pub struct Sources {
    /// What the staged copy goes by: its folder, and the names a build writes it as.
    roots: Vec<String>,
    /// Its files by their path in it: `None` for the plugin's own, the SDK's file for `cm-sdk/`.
    /// An SDK file the staging rewrote is left out: its lines are not the file's.
    files: BTreeMap<String, Option<PathBuf>>,
}

impl Sources {
    /// The source `staged` as copied to the folder `stage`, which a build may also write as any
    /// of `names`.
    pub fn new(staged: &Staged, stage: &Path, names: &[&str]) -> Self {
        let mut roots: Vec<String> = names.iter().map(|name| (*name).to_owned()).collect();
        if let Some(stage) = stage.to_str() {
            roots.push(stage.to_owned());
            // Windows writes a resolved folder as `\\?\C:\…`; tools may leave the prefix out.
            if let Some(plain) = stage.strip_prefix(r"\\?\") {
                roots.push(plain.to_owned());
            }
        }
        let in_sdk = format!("{}/", sdk::FOLDER);
        let files = staged
            .files
            .iter()
            .filter_map(|(path, content)| {
                if staged.sdk.is_none() || !path.starts_with(&in_sdk) {
                    return Some((path.clone(), None));
                }
                match content {
                    Content::Disk(file) => Some((path.clone(), Some(file.clone()))),
                    Content::Bytes(_) => None,
                }
            })
            .collect();
        Self { roots, files }
    }

    /// What a diagnostic gives as its `file` when a compiler that ran in the staged copy wrote
    /// `written`: the path in the plugin's folder, or the SDK's file; `None` for anything else.
    pub fn locate(&self, written: &str) -> Option<String> {
        let path = self.in_stage(written.trim())?;
        match self.files.get(&path)? {
            None => Some(path),
            Some(file) => Some(file.display().to_string()),
        }
    }

    /// `written` as a path in the staged copy, `/` between names.
    fn in_stage(&self, written: &str) -> Option<String> {
        let relative = match self.roots.iter().find_map(|root| under(written, root)) {
            Some(relative) => relative,
            None if is_rooted(written) => return None,
            None => written,
        };
        let mut names = Vec::new();
        for name in relative.split(['/', '\\']) {
            match name {
                "" | "." => {}
                ".." => return None,
                name => names.push(name),
            }
        }
        (!names.is_empty()).then(|| names.join("/"))
    }
}

/// What follows `root` and a separator in `path`.
fn under<'a>(path: &'a str, root: &str) -> Option<&'a str> {
    let root = root.trim_end_matches(['/', '\\']);
    path.strip_prefix(root)?.strip_prefix(['/', '\\'])
}

/// Whether `path` starts from a root or a drive rather than from where the tool ran.
fn is_rooted(path: &str) -> bool {
    let bytes = path.as_bytes();
    path.starts_with(['/', '\\'])
        || Path::new(path).is_absolute()
        || (bytes.len() >= 2 && bytes[0].is_ascii_alphabetic() && bytes[1] == b':')
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::report::SdkInfo;

    fn staged(with_sdk: bool) -> Staged {
        let mut staged = Staged::default();
        let files = [
            ("Cargo.toml", Content::Bytes(b"[workspace]".to_vec())),
            ("src/lib.rs", Content::Disk(PathBuf::from("/p/src/lib.rs"))),
            (
                "cm-sdk/rust/claude-manager-plugin/src/lib.rs",
                Content::Disk(PathBuf::from("/sdk/rust/claude-manager-plugin/src/lib.rs")),
            ),
            (
                "cm-sdk/rust/claude-manager-plugin/Cargo.toml",
                Content::Bytes(b"[package]".to_vec()),
            ),
        ];
        for (path, content) in files {
            staged.files.insert(path.to_owned(), content);
        }
        if with_sdk {
            staged.sdk = Some(SdkInfo {
                hash: String::new(),
                files: 1,
                packages: vec!["cm-sdk/rust/claude-manager-plugin".to_owned()],
            });
        }
        staged
    }

    #[test]
    fn plugin_files_are_named_by_their_path_in_its_folder() {
        let sources = Sources::new(&staged(true), Path::new("/t/stage"), &["/cm-plugin/source"]);
        for written in [
            "src/lib.rs",
            "./src/lib.rs",
            "src\\lib.rs",
            " src//lib.rs ",
            "/cm-plugin/source/src/lib.rs",
            "/cm-plugin/source\\src\\lib.rs",
            "/t/stage/src/lib.rs",
            "Cargo.toml",
        ] {
            let expected = if written == "Cargo.toml" {
                "Cargo.toml"
            } else {
                "src/lib.rs"
            };
            assert_eq!(
                sources.locate(written).as_deref(),
                Some(expected),
                "{written}"
            );
        }
    }

    #[test]
    fn sdk_files_are_named_in_the_sdks_folder() {
        let sources = Sources::new(&staged(true), Path::new("/t/stage"), &["/cm-plugin/source"]);
        let file = PathBuf::from("/sdk/rust/claude-manager-plugin/src/lib.rs");
        for written in [
            "cm-sdk/rust/claude-manager-plugin/src/lib.rs",
            "/cm-plugin/source/cm-sdk/rust/claude-manager-plugin/src/lib.rs",
        ] {
            assert_eq!(
                sources.locate(written),
                Some(file.display().to_string()),
                "{written}"
            );
        }
        let without_sdk = Sources::new(&staged(false), Path::new("/t/stage"), &[]);
        assert_eq!(
            without_sdk
                .locate("cm-sdk/rust/claude-manager-plugin/src/lib.rs")
                .as_deref(),
            Some("cm-sdk/rust/claude-manager-plugin/src/lib.rs")
        );
    }

    #[test]
    fn other_files_are_not_named() {
        let sources = Sources::new(&staged(true), Path::new("/t/stage"), &["/cm-plugin/source"]);
        for written in [
            "/cm-plugin/registry/serde-1.0.228/src/lib.rs",
            "/cm-plugin/sourcex/src/lib.rs",
            "/t/stagex/src/lib.rs",
            "/p/src/lib.rs",
            "C:\\p\\src\\lib.rs",
            "../stage/src/lib.rs",
            "src/../src/lib.rs",
            "src/main.rs",
            "cm-sdk/rust/claude-manager-plugin/Cargo.toml",
            "node_modules/x/index.d.ts",
            "",
            ".",
        ] {
            assert_eq!(sources.locate(written), None, "{written}");
        }
    }

    #[test]
    fn a_resolved_windows_folder_is_known_with_and_without_its_prefix() {
        let sources = Sources::new(&staged(true), Path::new(r"\\?\C:\t\stage"), &[]);
        for written in [r"\\?\C:\t\stage\src\lib.rs", r"C:\t\stage\src\lib.rs"] {
            assert_eq!(
                sources.locate(written).as_deref(),
                Some("src/lib.rs"),
                "{written}"
            );
        }
    }
}
