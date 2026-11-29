//! Where the `PATH` line goes for the user's shell, and the line added earlier.

use std::path::{Path, PathBuf};

use cm_platform::{ShellKind, added_path_block, check_shell_file, path_block, startup_file};
use cm_proto::{ApiError, ErrorCode};

use super::errors::shell_file_error;
use super::report::Probe;
use super::tilde;

pub(super) struct PathChange {
    pub(super) file: PathBuf,
    pub(super) block: String,
}

pub(super) fn plan_path_change(
    home: &Path,
    shell: Option<&Path>,
    probe: &Probe,
    dir: &Path,
) -> Result<PathChange, ApiError> {
    let Some(kind) = shell.and_then(ShellKind::of) else {
        return Err(ApiError::new(
            ErrorCode::ShortcutDirNotOnPath,
            "only the startup files of zsh, bash, and fish can be changed",
        )
        .with_param("dir", tilde(dir, home))
        .with_param(
            "shell",
            shell.map_or_else(|| "unknown".into(), |shell| shell.display().to_string()),
        ));
    };
    let config_dir = probe
        .as_ref()
        .ok()
        .and_then(|report| report.config_dir.as_deref())
        .map(Path::new)
        .filter(|config_dir| config_dir.is_absolute());
    let file = startup_file(kind, home, config_dir);
    check_shell_file(&file, home).map_err(|error| shell_file_error(&error, &file, dir, home))?;
    Ok(PathChange {
        block: path_block(kind, dir, home),
        file,
    })
}

/// The block that was added to `file` for `dir`.
pub(super) fn old_path_block(file: &Path, dir: &Path, home: &Path) -> String {
    added_path_block(file, dir, home)
}
