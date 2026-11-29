//! The terminal commands' links: one symbolic link per command name, all pointing at the
//! `cm` program, plus the `PATH` block a shell startup file may get. Only links and blocks
//! Claude Manager made are ever replaced or removed.

mod link_dir;
mod links;
mod path_block;
mod shell_file;

use std::fs;
use std::io;
use std::path::{Path, PathBuf};

use crate::shell::ShellKind;

pub use link_dir::{LinkDirError, check_link_dir, prepare_link_dir};
pub use links::{
    LinkChange, LinkError, LinkStatus, LinkTarget, command_names_in, install_link, link_status,
    remove_link,
};
pub use path_block::path_block;
pub use shell_file::{
    ShellFileError, add_path_block, check_shell_file, remove_path_block, startup_file,
};

/// The file the command `name` occupies in `dir`.
pub fn command_path(dir: &Path, name: &str) -> PathBuf {
    dir.join(name)
}

/// Whether `file` is where the command `name` lives.
pub fn is_command_file(file: &Path, name: &str) -> bool {
    file.file_name().is_some_and(|file| file == name)
}

/// Whether running `path` runs `program`, as Claude Manager's own links elsewhere do.
pub fn runs_program(path: &Path, program: &Path) -> bool {
    matches!(
        (fs::canonicalize(path), fs::canonicalize(program)),
        (Ok(path), Ok(program)) if path == program
    )
}

/// The block that was added to `file` for `dir`. zsh and bash share the same block; only
/// fish's differs.
pub fn added_path_block(file: &Path, dir: &Path, home: &Path) -> String {
    let kind = if file
        .extension()
        .is_some_and(|extension| extension == "fish")
    {
        ShellKind::Fish
    } else {
        ShellKind::Zsh
    };
    path_block(kind, dir, home)
}

/// A hidden name next to `path` for a temporary file.
fn sibling(path: &Path, purpose: &str) -> PathBuf {
    let name = path
        .file_name()
        .map_or_else(|| "file".into(), |name| name.to_string_lossy());
    path.with_file_name(format!(
        ".{name}.claude-manager-{purpose}-{}",
        std::process::id()
    ))
}

fn remove_if_present(path: &Path) -> io::Result<()> {
    match fs::remove_file(path) {
        Ok(()) => Ok(()),
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(()),
        Err(error) => Err(error),
    }
}
