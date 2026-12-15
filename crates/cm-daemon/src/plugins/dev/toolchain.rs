//! The developer's own Rust toolchain where rustup puts it, for a login shell that does not
//! have it in `PATH`: rustup adds `~/.cargo/bin` to the shell's files only when asked to, and
//! the person then adds it by hand in each terminal. Nothing is downloaded or installed.

use std::path::{Path, PathBuf};

#[cfg(windows)]
const CARGO: &str = "cargo.exe";
#[cfg(not(windows))]
const CARGO: &str = "cargo";
#[cfg(windows)]
const SEPARATOR: char = ';';
#[cfg(not(windows))]
const SEPARATOR: char = ':';
#[cfg(windows)]
const HOME: &str = "USERPROFILE";
#[cfg(not(windows))]
const HOME: &str = "HOME";

/// `environment`, with rustup's folder at the end of `PATH` when no `cargo` is in it.
pub(crate) fn completed(mut environment: Vec<(String, String)>) -> Vec<(String, String)> {
    let path = value(&environment, "PATH").unwrap_or_default();
    if path
        .split(SEPARATOR)
        .any(|folder| has_cargo(Path::new(folder)))
    {
        return environment;
    }
    let folder = match value(&environment, "CARGO_HOME") {
        Some(cargo_home) => PathBuf::from(cargo_home).join("bin"),
        None => match value(&environment, HOME) {
            Some(home) => PathBuf::from(home).join(".cargo").join("bin"),
            None => return environment,
        },
    };
    if !has_cargo(&folder) {
        return environment;
    }
    let folder = folder.to_string_lossy().into_owned();
    let path = if path.is_empty() {
        folder
    } else {
        format!("{path}{SEPARATOR}{folder}")
    };
    environment.retain(|(name, _)| !is(name, "PATH"));
    environment.push(("PATH".to_owned(), path));
    environment
}

fn value(environment: &[(String, String)], name: &str) -> Option<String> {
    environment
        .iter()
        .find(|(key, value)| is(key, name) && !value.is_empty())
        .map(|(_, value)| value.clone())
}

/// Variable names: any case on Windows, exact elsewhere.
fn is(key: &str, name: &str) -> bool {
    if cfg!(windows) {
        key.eq_ignore_ascii_case(name)
    } else {
        key == name
    }
}

fn has_cargo(folder: &Path) -> bool {
    !folder.as_os_str().is_empty() && folder.join(CARGO).is_file()
}

#[cfg(test)]
#[cfg(unix)]
mod tests {
    use super::*;

    fn path_of(environment: &[(String, String)]) -> &str {
        environment
            .iter()
            .find(|(name, _)| name == "PATH")
            .map(|(_, value)| value.as_str())
            .unwrap()
    }

    #[test]
    fn adds_rustups_folder_when_the_login_shell_has_no_cargo() {
        let home = tempfile::tempdir().unwrap();
        let bin = home.path().join(".cargo/bin");
        std::fs::create_dir_all(&bin).unwrap();
        std::fs::write(bin.join("cargo"), "").unwrap();
        let environment = vec![
            (
                "HOME".to_owned(),
                home.path().to_string_lossy().into_owned(),
            ),
            ("PATH".to_owned(), "/usr/bin:/bin".to_owned()),
        ];
        let completed = completed(environment);
        assert_eq!(
            path_of(&completed),
            format!("/usr/bin:/bin:{}", bin.display())
        );
        assert_eq!(completed.len(), 2);
    }

    #[test]
    fn leaves_a_path_with_cargo_alone() {
        let home = tempfile::tempdir().unwrap();
        let other = tempfile::tempdir().unwrap();
        for folder in [home.path().join(".cargo/bin"), other.path().to_owned()] {
            std::fs::create_dir_all(&folder).unwrap();
            std::fs::write(folder.join("cargo"), "").unwrap();
        }
        let path = format!("/usr/bin:{}", other.path().display());
        let environment = vec![
            (
                "HOME".to_owned(),
                home.path().to_string_lossy().into_owned(),
            ),
            ("PATH".to_owned(), path.clone()),
        ];
        assert_eq!(path_of(&completed(environment)), path);
        let nowhere = vec![
            ("HOME".to_owned(), "/nonexistent".to_owned()),
            ("PATH".to_owned(), "/usr/bin".to_owned()),
        ];
        assert_eq!(path_of(&completed(nowhere)), "/usr/bin");
    }
}
