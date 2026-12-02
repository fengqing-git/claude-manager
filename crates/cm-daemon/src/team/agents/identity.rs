//! Whether git on this computer knows who commits: `user.email` in the user's own global
//! settings (`~/.gitconfig`, `$XDG_CONFIG_HOME/git/config` and what they include). The files
//! are read, never run: the daemon runs no git on this computer (`docs/git-guard.md`). The
//! repository's own setting is asked of git in the account's Linux.

use std::path::{Path, PathBuf};

/// Most files read, includes included.
const MAX_FILES: usize = 16;
const MAX_FILE_BYTES: u64 = 256 * 1024;

/// Blocking. `xdg_config_home` comes from the login environment.
pub(in crate::team) fn has_global_email(home: &Path, xdg_config_home: Option<&str>) -> bool {
    let xdg = xdg_config_home
        .filter(|value| !value.is_empty())
        .map_or_else(|| home.join(".config"), PathBuf::from);
    let mut pending = vec![home.join(".gitconfig"), xdg.join("git").join("config")];
    let mut read = 0;
    while let Some(file) = pending.pop() {
        if read >= MAX_FILES {
            break;
        }
        read += 1;
        let Some(text) = load(&file) else {
            continue;
        };
        let found = scan(&text);
        if found.has_email {
            return true;
        }
        let base = file.parent().unwrap_or(home).to_owned();
        pending.extend(found.includes.iter().map(|path| expand(path, &base, home)));
    }
    false
}

fn load(file: &Path) -> Option<String> {
    use std::io::Read;
    let mut text = String::new();
    std::fs::File::open(file)
        .ok()?
        .take(MAX_FILE_BYTES)
        .read_to_string(&mut text)
        .ok()?;
    Some(text)
}

#[derive(Debug, Default, PartialEq, Eq)]
struct Found {
    has_email: bool,
    includes: Vec<String>,
}

/// The parts of git's config syntax that matter here: `[section "sub"]` headers (case
/// insensitive), `key = value` lines, comments. Conditions on includes count as met.
fn scan(text: &str) -> Found {
    let mut found = Found::default();
    let mut section = String::new();
    for raw in text.lines() {
        let mut line = raw.trim();
        if let Some(rest) = line.strip_prefix('[') {
            let Some((header, after)) = rest.split_once(']') else {
                continue;
            };
            section = header
                .split(|character: char| character.is_whitespace() || character == '"')
                .next()
                .unwrap_or_default()
                .to_ascii_lowercase();
            line = after.trim();
        }
        if line.is_empty() || line.starts_with(['#', ';']) {
            continue;
        }
        let Some((key, value)) = line.split_once('=') else {
            continue;
        };
        let key = key.trim().to_ascii_lowercase();
        let value = value.trim().trim_matches('"').trim();
        match (section.as_str(), key.as_str()) {
            ("user", "email") if !value.is_empty() => found.has_email = true,
            ("include" | "includeif", "path") if !value.is_empty() => {
                found.includes.push(value.to_owned());
            }
            _ => {}
        }
    }
    found
}

fn expand(path: &str, base: &Path, home: &Path) -> PathBuf {
    match path.strip_prefix("~/") {
        Some(rest) => home.join(rest),
        None => base.join(path),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn finds_the_email_in_the_user_section_only() {
        assert!(scan("[user]\n\tname = Zoe\n\temail = zoe@example.com\n").has_email);
        assert!(scan("[User]\nEMAIL=\"z@example.com\"\n").has_email);
        assert!(!scan("[sendemail]\n\temail = z@example.com\n").has_email);
        assert!(!scan("[user]\n\temail =\n# email = x\n").has_email);
        assert!(scan("[user] email = inline@example.com\n").has_email);
    }

    #[test]
    fn follows_includes_with_and_without_conditions() {
        let dir = tempfile::tempdir().unwrap();
        let home = dir.path();
        std::fs::write(
            home.join(".gitconfig"),
            "[includeIf \"gitdir:~/work/\"]\n\tpath = ~/.gitconfig-work\n",
        )
        .unwrap();
        assert!(!has_global_email(home, None));
        std::fs::write(
            home.join(".gitconfig-work"),
            "[user]\nemail = w@example.com\n",
        )
        .unwrap();
        assert!(has_global_email(home, None));
    }

    #[test]
    fn reads_the_xdg_file_and_survives_include_loops() {
        let dir = tempfile::tempdir().unwrap();
        let home = dir.path().join("home");
        let xdg = dir.path().join("xdg");
        std::fs::create_dir_all(xdg.join("git")).unwrap();
        std::fs::create_dir_all(&home).unwrap();
        std::fs::write(home.join(".gitconfig"), "[include]\npath = .gitconfig\n").unwrap();
        assert!(!has_global_email(&home, None));
        std::fs::write(xdg.join("git/config"), "[user]\nemail = x@example.com\n").unwrap();
        assert!(has_global_email(&home, xdg.to_str()));
        assert!(
            !has_global_email(&home, None),
            "the default XDG folder has none"
        );
    }
}
