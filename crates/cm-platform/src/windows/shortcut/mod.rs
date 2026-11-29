//! The terminal commands on Windows: one copy of the `cm` program per command name, each
//! `{name}.exe`, plus the commands' folder in the user's `PATH` variable, only with the user's
//! consent. Only copies and entries Claude Manager made are ever replaced or removed.

mod content;
mod files;
mod link_dir;
mod links;
pub(crate) mod registry;
mod user_path;

use std::fs;
use std::path::{Path, PathBuf};

use crate::path_list;
use crate::shell::ShellKind;

pub use link_dir::{LinkDirError, check_link_dir, prepare_link_dir};
pub use links::{
    LinkChange, LinkError, LinkStatus, LinkTarget, command_names_in, install_link, link_status,
    remove_link,
};
pub use user_path::{
    ShellFileError, add_path_block, check_shell_file, remove_path_block, startup_file,
};

/// The file the command `name` occupies in `dir`.
pub fn command_path(dir: &Path, name: &str) -> PathBuf {
    dir.join(format!("{name}.exe"))
}

/// Whether `file` is where the command `name` lives; Windows ignores case in file names.
pub fn is_command_file(file: &Path, name: &str) -> bool {
    file.file_name()
        .and_then(|file| file.to_str())
        .is_some_and(|file| file.eq_ignore_ascii_case(&format!("{name}.exe")))
}

/// Whether running `path` runs `program`: it is the program itself, or a regular file with
/// the very same bytes, as Claude Manager's own copies elsewhere are.
pub fn runs_program(path: &Path, program: &Path) -> bool {
    let is_same_file = matches!(
        (fs::canonicalize(path), fs::canonicalize(program)),
        (Ok(path), Ok(program)) if path == program
    );
    is_same_file
        || crate::open_without_links(path)
            .and_then(|file| content::is_copy_of(&file, program))
            .unwrap_or(false)
}

/// The entry that puts `dir` on the user's `PATH`: the folder itself.
pub fn path_block(_kind: ShellKind, dir: &Path, _home: &Path) -> String {
    path_list::entry_for(&dir.to_string_lossy())
}

/// The entry that was added to `file` for `dir`.
pub fn added_path_block(_file: &Path, dir: &Path, home: &Path) -> String {
    path_block(ShellKind::Windows, dir, home)
}
