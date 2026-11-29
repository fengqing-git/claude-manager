//! What opens a target: VS Code when it is installed, otherwise the system's plain text editor
//! for files and the file manager for folders. Never the program the file type belongs to.

use std::path::PathBuf;

#[cfg(target_os = "macos")]
pub(super) use super::macos::{has_vscode, run};
use super::target::{Kind, Target};
use super::vscode;
#[cfg(windows)]
pub(super) use super::windows::{has_vscode, run};

#[derive(Debug, PartialEq, Eq)]
pub(super) enum Action {
    /// A `vscode://file/…` link: VS Code opens the file, at a line, or the folder.
    VsCode(String),
    /// TextEdit (`open -t`) or Notepad.
    TextEditor(PathBuf),
    /// Finder or File Explorer, with the folder selected.
    FileManager(PathBuf),
}

impl Action {
    pub(super) fn choose(target: &Target, line: Option<u32>, has_vscode: bool) -> Self {
        let line = line.filter(|_| target.kind == Kind::File);
        if has_vscode
            && !vscode::opens_as_workspace(&target.path)
            && let Some(url) = vscode::file_url(&target.path, line)
        {
            return Self::VsCode(url);
        }
        match target.kind {
            Kind::File => Self::TextEditor(target.path.clone()),
            Kind::Folder => Self::FileManager(target.path.clone()),
        }
    }

    /// For the log, which never gets the path.
    pub(super) fn label(&self) -> &'static str {
        match self {
            Self::VsCode(_) => "vscode",
            Self::TextEditor(_) => "text_editor",
            Self::FileManager(_) => "file_manager",
        }
    }
}

#[cfg(test)]
mod tests {
    use pretty_assertions::assert_eq;

    use super::*;

    #[cfg(not(windows))]
    const ROOT: &str = "/Users/me/shared";
    #[cfg(windows)]
    const ROOT: &str = r"C:\Users\me\shared";

    fn target(name: &str, kind: Kind) -> Target {
        Target {
            path: PathBuf::from(ROOT).join(name),
            kind,
        }
    }

    #[test]
    fn vscode_opens_files_at_their_line_and_folders_without_one() {
        let file = target("run.command", Kind::File);
        let Action::VsCode(url) = Action::choose(&file, Some(12), true) else {
            panic!("expected VS Code");
        };
        assert!(
            url.starts_with("vscode://file/") && url.ends_with("run.command:12"),
            "{url}"
        );
        let folder = target("Tool.app", Kind::Folder);
        let Action::VsCode(url) = Action::choose(&folder, Some(12), true) else {
            panic!("expected VS Code");
        };
        assert!(url.ends_with("/Tool.app"), "{url}");
    }

    #[test]
    fn without_vscode_files_go_to_the_text_editor_and_folders_to_the_file_manager() {
        for name in ["install.sh", "run.command", "script.py", "notes.md"] {
            let file = target(name, Kind::File);
            assert_eq!(
                Action::choose(&file, Some(3), false),
                Action::TextEditor(file.path.clone())
            );
        }
        let folder = target("Tool.app", Kind::Folder);
        assert_eq!(
            Action::choose(&folder, None, false),
            Action::FileManager(folder.path.clone())
        );
    }

    #[test]
    fn workspace_files_never_reach_vscode() {
        let file = target("team.code-workspace", Kind::File);
        assert_eq!(
            Action::choose(&file, Some(1), true),
            Action::TextEditor(file.path.clone())
        );
        let folder = target("odd.code-workspace", Kind::Folder);
        assert_eq!(
            Action::choose(&folder, None, true),
            Action::FileManager(folder.path.clone())
        );
    }
}
