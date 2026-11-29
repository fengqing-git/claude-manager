//! The terminal commands: `cm` and one `claudeN` per account, kept as links to the `cm`
//! program in a single folder.

use cm_model::{InstanceId, ManagerName};
use serde::{Deserialize, Serialize};

/// Parameters of `shortcuts.install`.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase", default)]
pub struct InstallShortcuts {
    /// Folder for the links. Defaults to the folder they are installed in, then to the
    /// profile's standard folder.
    pub dir: Option<String>,
    /// Also add the folder to `PATH` in the shell's startup file. Only with the user's consent.
    pub add_to_path: bool,
}

/// What the terminal commands look like now. Result of every `shortcuts.*` method.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct ShortcutStatus {
    pub installed: bool,
    /// Where the links are, or would be installed.
    pub dir: String,
    pub manager_name: ManagerName,
    /// The login shell recorded for the user.
    pub shell: Option<String>,
    /// Whether a new terminal searches `dir`; absent when the shell could not be asked.
    pub dir_on_path: Option<bool>,
    /// Why the shell could not be asked.
    pub shell_problem: Option<ShellProblem>,
    /// The startup file holding the `PATH` block Claude Manager added.
    pub rc_file: Option<String>,
    /// The manager command first, then one per account.
    pub commands: Vec<CommandStatus>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct CommandStatus {
    pub name: String,
    /// The account this command opens; absent for the manager command.
    pub instance: Option<InstanceId>,
    pub link: LinkState,
    /// What a new terminal runs for this name; absent when the shell could not be asked.
    pub resolution: Option<Resolution>,
}

/// What is in the folder under a command's name.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub enum LinkState {
    Missing,
    /// A link to this Claude Manager's `cm`.
    Installed,
    /// A Claude Manager link whose program is gone, for example after the app moved.
    Broken,
    /// Something else that Claude Manager never replaces.
    Conflict,
}

/// What a new terminal runs when the user types a command's name.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(tag = "kind", rename_all = "camelCase")]
pub enum Resolution {
    /// The command's link.
    Ours,
    NotFound,
    /// The remaining kinds run instead of the link.
    Alias {
        definition: String,
    },
    Function {
        file: Option<String>,
    },
    Builtin,
    Keyword,
    Program {
        path: String,
    },
}

impl Resolution {
    /// Whether something other than the command's link answers to its name.
    pub fn is_shadowed(&self) -> bool {
        !matches!(self, Self::Ours | Self::NotFound)
    }
}

/// Why the login shell could not be asked.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub enum ShellProblem {
    /// Only zsh, bash, and fish are understood.
    Unsupported,
    TimedOut,
    Failed,
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    #[test]
    fn resolutions_are_tagged_objects() {
        assert_eq!(
            serde_json::to_value(Resolution::Alias {
                definition: "claude1='ssh vm'".into()
            })
            .unwrap(),
            json!({"kind": "alias", "definition": "claude1='ssh vm'"})
        );
        assert_eq!(
            serde_json::to_value(Resolution::NotFound).unwrap(),
            json!({"kind": "notFound"})
        );
        assert!(Resolution::Builtin.is_shadowed());
        assert!(!Resolution::Ours.is_shadowed());
    }

    #[test]
    fn install_parameters_default_to_no_changes_in_shell_files() {
        let params: InstallShortcuts = serde_json::from_value(json!({})).unwrap();
        assert_eq!(params, InstallShortcuts::default());
        assert!(!params.add_to_path);
    }
}
