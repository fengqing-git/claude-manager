//! The text of an installed account-level plugin: what its package carries under `account/` (the
//! `skills/`, `commands/` and `agents/` of its source), checked file by file and read whole, as the
//! Claude Code plugin its accounts' conversations load. Only Markdown passes; hooks, scripts and
//! programs anywhere in the folder refuse the whole package.

use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::io::{ErrorKind, Read};
use std::path::Path;

use serde::Deserialize;
use thiserror::Error;

use super::AccountText;
use super::markdown::{self, Kind, Refusal};

const MANIFEST: &str = "cm-plugin.json";
const FOLDER: &str = "account";
const MAX_MANIFEST: u64 = 256 * 1024;
/// Bytes of one file, and of all of them together.
pub(crate) const MAX_FILE: u64 = 64 * 1024;
pub(crate) const MAX_TEXT: u64 = 512 * 1024;
/// Files and folders under `account/`, and how deep they go.
const MAX_ENTRIES: usize = 400;
const MAX_DEPTH: usize = 8;
/// Of each of `skills`, `commands` and `agents`.
const MAX_DECLARED: usize = 50;
const MAX_PATH: usize = 200;

#[derive(Debug, Error)]
pub(crate) enum TextError {
    #[error("could not read {path}: {source}")]
    Read {
        path: String,
        #[source]
        source: std::io::Error,
    },
    #[error("the manifest is not valid: {0}")]
    Manifest(String),
    #[error("an app-level plugin carries an account folder")]
    AppLevel,
    #[error("the manifest names {0}, which is not a skill, a command or an agent")]
    Declared(String),
    #[error("{0} is a link or a special file")]
    NotFile(String),
    #[error("{0} is not in skills/, commands/ or agents/")]
    Outside(String),
    #[error("{0} is not Markdown; hooks, scripts and programs are refused")]
    NotMarkdown(String),
    #[error("{0} is not declared in the manifest")]
    Undeclared(String),
    #[error("{0} is declared in the manifest but missing")]
    Missing(String),
    #[error("{0} has a name that is not allowed")]
    Name(String),
    #[error("{0} is larger than {MAX_FILE} bytes")]
    TooLarge(String),
    #[error("the account files are larger than {MAX_TEXT} bytes together")]
    TooMuch,
    #[error("the account folder has too many files or folders, or goes too deep")]
    TooMany,
    #[error("{0} is not UTF-8 text")]
    NotText(String),
    #[error("{path}: {refusal}")]
    Refused { path: String, refusal: Refusal },
}

#[derive(Deserialize)]
struct Manifest {
    slug: String,
    kind: String,
    #[serde(default)]
    account: Option<Declared>,
}

#[derive(Default, Deserialize)]
#[serde(deny_unknown_fields)]
struct Declared {
    #[serde(default)]
    skills: Vec<String>,
    #[serde(default)]
    commands: Vec<String>,
    #[serde(default)]
    agents: Vec<String>,
}

/// What the manifest declares, as paths under `account/`.
#[derive(Default)]
struct Wanted {
    /// `skills/<name>` of each declared skill.
    skills: BTreeSet<String>,
    files: BTreeSet<String>,
}

/// Checks and reads the account text of the package unpacked at `package`. `None`: an app-level
/// plugin, or an account-level one without skills, commands or agents. Run it when installing,
/// to refuse a package, and again when starting the plugin, for what it hands its accounts.
pub(crate) fn load(package: &Path) -> Result<Option<AccountText>, TextError> {
    let manifest = read_manifest(&package.join(MANIFEST))?;
    if !super::is_valid_slug(&manifest.slug) {
        return Err(TextError::Manifest(format!(
            "the slug {:?} is not valid",
            manifest.slug
        )));
    }
    let folder = package.join(FOLDER);
    let has_folder = match fs::symlink_metadata(&folder) {
        Ok(metadata) if metadata.is_dir() => true,
        Ok(_) => return Err(TextError::NotFile(FOLDER.to_owned())),
        Err(error) if error.kind() == ErrorKind::NotFound => false,
        Err(source) => {
            return Err(TextError::Read {
                path: FOLDER.to_owned(),
                source,
            });
        }
    };
    if manifest.kind != "account" {
        return if has_folder {
            Err(TextError::AppLevel)
        } else {
            Ok(None)
        };
    }
    let wanted = wanted(manifest.account.unwrap_or_default())?;
    let found = if has_folder {
        walk(&folder)?
    } else {
        Vec::new()
    };
    let mut kinds = BTreeMap::new();
    for relative in &found {
        kinds.insert(relative.clone(), classify(relative, &wanted)?);
    }
    if let Some(missing) = wanted.files.iter().find(|file| !kinds.contains_key(*file)) {
        return Err(TextError::Missing(shown(missing)));
    }
    if kinds.is_empty() {
        return Ok(None);
    }
    let mut files = BTreeMap::new();
    let mut total = 0;
    for (relative, kind) in kinds {
        let text = read_text(&folder.join(&relative), &relative, &mut total)?;
        markdown::check(kind, &text).map_err(|refusal| TextError::Refused {
            path: shown(&relative),
            refusal,
        })?;
        files.insert(relative, text);
    }
    Ok(Some(AccountText::new(&manifest.slug, files)))
}

fn read_manifest(path: &Path) -> Result<Manifest, TextError> {
    let bytes = read_limited(path, MAX_MANIFEST, MANIFEST)?
        .ok_or_else(|| TextError::Manifest(format!("it is larger than {MAX_MANIFEST} bytes")))?;
    serde_json::from_slice(&bytes).map_err(|error| TextError::Manifest(error.to_string()))
}

fn wanted(declared: Declared) -> Result<Wanted, TextError> {
    let mut wanted = Wanted::default();
    for (paths, top) in [
        (&declared.skills, "skills"),
        (&declared.commands, "commands"),
        (&declared.agents, "agents"),
    ] {
        if paths.len() > MAX_DECLARED {
            return Err(TextError::Manifest(format!(
                "more than {MAX_DECLARED} {top}"
            )));
        }
        for path in paths {
            let parts: Vec<&str> = path.split('/').collect();
            let is_valid = path.len() <= MAX_PATH
                && parts.iter().all(|part| is_valid_name(part))
                && parts[0] == top
                && match top {
                    "skills" => parts.len() == 3 && parts[2] == "SKILL.md",
                    _ => parts.len() >= 2 && is_markdown(path),
                };
            if !is_valid {
                return Err(TextError::Declared(path.clone()));
            }
            if top == "skills" {
                wanted.skills.insert(parts[..2].join("/"));
            }
            wanted.files.insert(path.clone());
        }
    }
    Ok(wanted)
}

/// Every file under `folder`, as `/`-separated paths below it; links and special files refuse
/// the package.
fn walk(folder: &Path) -> Result<Vec<String>, TextError> {
    let mut files = Vec::new();
    let mut entries = 0;
    let mut pending = vec![(folder.to_owned(), String::new(), 0)];
    while let Some((path, relative, depth)) = pending.pop() {
        let listing = fs::read_dir(&path).map_err(|source| TextError::Read {
            path: shown(&relative),
            source,
        })?;
        for entry in listing {
            let entry = entry.map_err(|source| TextError::Read {
                path: shown(&relative),
                source,
            })?;
            entries += 1;
            if entries > MAX_ENTRIES {
                return Err(TextError::TooMany);
            }
            let name = entry.file_name();
            let name = name.to_str().unwrap_or_default();
            let child = if relative.is_empty() {
                name.to_owned()
            } else {
                format!("{relative}/{name}")
            };
            if !is_valid_name(name) || child.len() > MAX_PATH {
                return Err(TextError::Name(shown(&child)));
            }
            let kind = entry.file_type().map_err(|source| TextError::Read {
                path: shown(&child),
                source,
            })?;
            if kind.is_dir() {
                if depth + 1 >= MAX_DEPTH {
                    return Err(TextError::TooMany);
                }
                pending.push((entry.path(), child, depth + 1));
            } else if kind.is_file() {
                files.push(child);
            } else {
                return Err(TextError::NotFile(shown(&child)));
            }
        }
    }
    files.sort();
    Ok(files)
}

fn classify(relative: &str, wanted: &Wanted) -> Result<Kind, TextError> {
    let Some((top, rest)) = relative.split_once('/') else {
        return Err(TextError::Outside(shown(relative)));
    };
    if !matches!(top, "skills" | "commands" | "agents") {
        return Err(TextError::Outside(shown(relative)));
    }
    if !is_markdown(relative) {
        return Err(TextError::NotMarkdown(shown(relative)));
    }
    let undeclared = || TextError::Undeclared(shown(relative));
    match top {
        "skills" => {
            let (skill, _) = rest.split_once('/').ok_or_else(undeclared)?;
            if !wanted.skills.contains(&format!("skills/{skill}")) {
                return Err(undeclared());
            }
            let is_skill = relative
                .rsplit('/')
                .next()
                .is_some_and(|name| name.eq_ignore_ascii_case("SKILL.md"));
            Ok(if is_skill {
                Kind::Skill
            } else {
                Kind::SkillFile
            })
        }
        _ if !wanted.files.contains(relative) => Err(undeclared()),
        "commands" => Ok(Kind::Command),
        _ => Ok(Kind::Agent),
    }
}

fn read_text(path: &Path, relative: &str, total: &mut u64) -> Result<String, TextError> {
    let bytes = read_limited(path, MAX_FILE, relative)?
        .ok_or_else(|| TextError::TooLarge(shown(relative)))?;
    *total += bytes.len() as u64;
    if *total > MAX_TEXT {
        return Err(TextError::TooMuch);
    }
    String::from_utf8(bytes).map_err(|_| TextError::NotText(shown(relative)))
}

/// The file's bytes, `None` past `limit`; never through a link.
fn read_limited(path: &Path, limit: u64, shown_as: &str) -> Result<Option<Vec<u8>>, TextError> {
    let failed = |source| TextError::Read {
        path: shown_as.to_owned(),
        source,
    };
    if !fs::symlink_metadata(path).map_err(failed)?.is_file() {
        return Err(TextError::NotFile(shown_as.to_owned()));
    }
    let mut bytes = Vec::new();
    fs::File::open(path)
        .map_err(failed)?
        .take(limit + 1)
        .read_to_end(&mut bytes)
        .map_err(failed)?;
    Ok((bytes.len() as u64 <= limit).then_some(bytes))
}

/// A file or folder name: at most 64 ASCII letters, digits, `_`, `-` and `.`, starting with a
/// letter, a digit or `_` and not ending with `.`.
fn is_valid_name(name: &str) -> bool {
    let bytes = name.as_bytes();
    let is_edge = |byte: u8| byte.is_ascii_alphanumeric() || byte == b'_';
    let is_inner = |byte: u8| is_edge(byte) || byte == b'.' || byte == b'-';
    match bytes {
        [] => false,
        [only] => is_edge(*only),
        [first, middle @ .., last] => {
            bytes.len() <= 64
                && is_edge(*first)
                && middle.iter().all(|byte| is_inner(*byte))
                && (is_edge(*last) || *last == b'-')
        }
    }
}

fn is_markdown(path: &str) -> bool {
    let bytes = path.as_bytes();
    bytes.len() > 3 && bytes[bytes.len() - 3..].eq_ignore_ascii_case(b".md")
}

fn shown(relative: &str) -> String {
    format!("{FOLDER}/{relative}")
}

#[cfg(test)]
#[path = "package_tests.rs"]
mod tests;
