//! The user's home folder, as the user database records it.

use std::io;
use std::path::PathBuf;

use nix::unistd::{Uid, User};

use crate::overrides::{EnvOverride, env_override};

/// The current user's home folder from the user database (`getpwuid_r`). `$HOME` is never
/// read: the folders the app protects, shares and writes to must not move with a changed
/// environment. Outside the installed app, tests that run separate programs point them at a
/// temporary home with `CM_USER_HOME` (an absolute path).
pub fn user_home_dir() -> io::Result<PathBuf> {
    if let Some(home) = env_override(EnvOverride::UserHome).filter(|home| !home.is_empty()) {
        let home = PathBuf::from(home);
        if !home.is_absolute() {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "CM_USER_HOME must be an absolute path",
            ));
        }
        return Ok(home);
    }
    let user = User::from_uid(Uid::current())
        .map_err(io::Error::from)?
        .ok_or_else(|| {
            io::Error::new(
                io::ErrorKind::NotFound,
                "the current user has no entry in the user database",
            )
        })?;
    if !user.dir.is_absolute() {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "the user database records no absolute home folder",
        ));
    }
    Ok(user.dir)
}

#[cfg(test)]
mod tests {
    use std::process::Command;

    use super::*;

    /// Run by `ignores_home_in_the_environment` in a child with another `$HOME`.
    #[test]
    #[ignore = "helper process for ignores_home_in_the_environment"]
    fn helper_prints_the_home_folder() {
        if std::env::var_os("PRINT_USER_HOME").is_some() {
            println!("home={}", user_home_dir().unwrap().display());
        }
    }

    fn home_in_child(environment: &[(&str, &str)]) -> String {
        let mut command = Command::new(std::env::current_exe().unwrap());
        command
            .args(["--ignored", "--exact", "--nocapture"])
            .arg("home::tests::helper_prints_the_home_folder")
            .env_remove("CM_USER_HOME")
            .env("PRINT_USER_HOME", "1")
            .envs(environment.iter().copied());
        let output = crate::std_child_output(&mut command).unwrap();
        String::from_utf8_lossy(&output.stdout).into_owned()
    }

    #[test]
    fn ignores_home_in_the_environment() {
        let expected = User::from_uid(Uid::current()).unwrap().unwrap().dir;
        let stdout = home_in_child(&[("HOME", "/nonexistent-home")]);
        assert!(
            stdout.contains(&format!("home={}", expected.display())),
            "{stdout}"
        );
    }

    #[test]
    fn programs_outside_the_app_take_a_home_for_tests() {
        let stdout = home_in_child(&[("CM_USER_HOME", "/tmp/test-home")]);
        assert!(stdout.contains("home=/tmp/test-home\n"), "{stdout}");
    }
}
