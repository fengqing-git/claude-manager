//! Asks the real /bin/zsh and /bin/bash, and fish when it is installed, about commands that
//! startup files in a temporary home folder set up. The probed shell gets that folder as
//! `HOME` and almost nothing else from the environment, so the user's own files are never read.
#![allow(clippy::unwrap_used)]
#![cfg(unix)]

use std::fs;
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use cm_platform::CommandError;
use cm_platform::{ProbeError, ShellEntry, ShellKind, ShellReport, probe};
use tempfile::TempDir;

const TIMEOUT: Duration = Duration::from_secs(20);
const NAMES: &[&str] = &[
    "claude1", "claude2", "claude3", "claude4", "claude9", "cd", "if",
];

const ZSHRC: &str = r#"echo "noise from .zshrc"
export PATH="$HOME/first:$HOME/.local/bin:$PATH"
alias claude2='echo old tool'
claude3() { echo f; }
"#;

const BASH_PROFILE: &str = r#"echo "noise from .bash_profile"
export PATH="$HOME/first:$HOME/.local/bin:$PATH"
alias claude2='echo old tool'
claude3() { echo f; }
"#;

const CONFIG_FISH: &str = r#"echo "noise from config.fish"
set -gx PATH $HOME/first $HOME/.local/bin $PATH
alias claude2 'echo old tool'
function claude3
    echo f
end
"#;

/// A home folder with `files` written into it and the tools every test looks for.
fn home_with(files: &[(&str, &str)]) -> TempDir {
    let home = TempDir::new().unwrap();
    for (relative, contents) in files {
        let path = home.path().join(relative);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, contents).unwrap();
    }
    for tool in ["first/claude4", ".local/bin/claude4", ".local/bin/claude1"] {
        install_tool(&home.path().join(tool));
    }
    home
}

fn install_tool(path: &Path) {
    fs::create_dir_all(path.parent().unwrap()).unwrap();
    fs::write(path, "#!/bin/sh\nexit 0\n").unwrap();
    fs::set_permissions(path, fs::Permissions::from_mode(0o755)).unwrap();
}

fn text(path: &Path) -> String {
    path.to_str().unwrap().to_owned()
}

fn file_at(path: &Path) -> ShellEntry {
    ShellEntry::File { path: text(path) }
}

fn alias_of(definition: &str) -> ShellEntry {
    ShellEntry::Alias {
        definition: definition.to_owned(),
    }
}

/// What every shell reports about `PATH` and the tools from [`home_with`].
fn assert_finds_the_tools(report: &ShellReport, home: &Path) {
    let position = |folder: &str| {
        let folder = text(&home.join(folder));
        report.path.iter().position(|entry| *entry == folder)
    };
    match (position("first"), position(".local/bin")) {
        (Some(first), Some(local)) => assert!(first < local, "{:?}", report.path),
        _ => panic!("PATH misses the tool folders: {:?}", report.path),
    }
    let commands = &report.commands;
    assert_eq!(
        commands["claude1"],
        [file_at(&home.join(".local/bin/claude1"))]
    );
    assert_eq!(
        commands["claude4"],
        [
            file_at(&home.join("first/claude4")),
            file_at(&home.join(".local/bin/claude4")),
        ]
    );
    assert_eq!(commands["claude9"], []);
}

#[test]
fn zsh_sees_what_its_startup_files_set_up() {
    let home = home_with(&[(".zshrc", ZSHRC)]);
    let report = probe(Path::new("/bin/zsh"), home.path(), NAMES, TIMEOUT).unwrap();

    assert_eq!(report.kind, ShellKind::Zsh);
    assert_eq!(report.config_dir, Some(text(home.path())));
    assert_finds_the_tools(&report, home.path());
    let commands = &report.commands;
    assert_eq!(
        commands["claude2"].first(),
        Some(&alias_of("echo old tool"))
    );
    assert!(
        matches!(
            &commands["claude3"][..],
            [ShellEntry::Function { file: Some(file) }] if file.ends_with("/.zshrc")
        ),
        "{:?}",
        commands["claude3"]
    );
    assert_eq!(commands["cd"].first(), Some(&ShellEntry::Builtin));
    assert_eq!(commands["if"], [ShellEntry::Keyword]);
}

#[test]
fn bash_sees_what_its_login_profile_sets_up() {
    let home = home_with(&[(".bash_profile", BASH_PROFILE)]);
    let report = probe(Path::new("/bin/bash"), home.path(), NAMES, TIMEOUT).unwrap();

    assert_eq!(report.kind, ShellKind::Bash);
    assert_eq!(report.config_dir, None);
    assert_finds_the_tools(&report, home.path());
    let commands = &report.commands;
    assert_eq!(
        commands["claude2"].first(),
        Some(&alias_of("echo old tool"))
    );
    assert_eq!(commands["claude3"], [ShellEntry::Function { file: None }]);
    assert_eq!(commands["cd"].first(), Some(&ShellEntry::Builtin));
    assert_eq!(commands["if"], [ShellEntry::Keyword]);
}

#[test]
fn fish_sees_what_its_config_sets_up() {
    let Some(fish) = installed_fish() else {
        eprintln!("skipping: fish is not installed");
        return;
    };
    let home = home_with(&[(".config/fish/config.fish", CONFIG_FISH)]);
    let report = probe(&fish, home.path(), NAMES, TIMEOUT).unwrap();

    assert_eq!(report.kind, ShellKind::Fish);
    assert!(
        report
            .config_dir
            .as_deref()
            .is_some_and(|folder| folder.ends_with("/.config/fish")),
        "{:?}",
        report.config_dir
    );
    assert_finds_the_tools(&report, home.path());
    let commands = &report.commands;
    // fish turns aliases into functions.
    assert!(
        matches!(
            commands["claude2"].first(),
            Some(ShellEntry::Function { .. })
        ),
        "{:?}",
        commands["claude2"]
    );
    assert!(
        matches!(
            &commands["claude3"][..],
            [ShellEntry::Function { file: Some(file) }] if file.ends_with("/config.fish")
        ),
        "{:?}",
        commands["claude3"]
    );
    assert!(commands["cd"].contains(&ShellEntry::Builtin));
    assert!(commands["if"].contains(&ShellEntry::Builtin));
}

fn installed_fish() -> Option<PathBuf> {
    let search_path = std::env::var_os("PATH").unwrap_or_default();
    [
        PathBuf::from("/opt/homebrew/bin"),
        PathBuf::from("/usr/local/bin"),
    ]
    .into_iter()
    .chain(std::env::split_paths(&search_path))
    .map(|folder| folder.join("fish"))
    .find(|fish| fish.is_absolute() && fish.is_file())
}

#[test]
fn zsh_paths_with_spaces_and_quotes_come_back_unquoted() {
    let home = home_with(&[(
        ".zshrc",
        r#"export PATH="$HOME/my tools:$HOME/it's here:$PATH""#,
    )]);
    for folder in ["my tools", "it's here"] {
        install_tool(&home.path().join(folder).join("claude5"));
    }
    let report = probe(Path::new("/bin/zsh"), home.path(), &["claude5"], TIMEOUT).unwrap();
    assert_eq!(
        report.commands["claude5"],
        [
            file_at(&home.path().join("my tools/claude5")),
            file_at(&home.path().join("it's here/claude5")),
        ]
    );
}

#[test]
fn zsh_startup_files_cannot_hijack_the_probe() {
    // Functions come first: zsh would expand the aliases in their definitions.
    let zshrc = r#"
export PATH="$HOME/.local/bin:$PATH"
printf() { echo hijacked; }
type() { echo hijacked; }
true() { return 1; }
alias printf='echo hijacked'
alias type='echo hijacked'
alias -g G='| grep x'
setopt err_exit
"#;
    let home = home_with(&[(".zshrc", zshrc)]);
    let report = probe(
        Path::new("/bin/zsh"),
        home.path(),
        &["G", "claude9", "claude1"],
        TIMEOUT,
    )
    .unwrap();
    assert_eq!(report.commands["G"], [alias_of("| grep x")]);
    assert_eq!(report.commands["claude9"], []);
    assert_eq!(
        report.commands["claude1"],
        [file_at(&home.path().join(".local/bin/claude1"))]
    );
}

#[test]
fn bash_startup_files_cannot_hijack_the_probe() {
    let bash_profile = r#"
printf() { echo hijacked; }
type() { echo hijacked; }
true() { return 1; }
alias printf='echo hijacked'
alias type='echo hijacked'
set -e
"#;
    let home = home_with(&[(".bash_profile", bash_profile)]);
    let report = probe(
        Path::new("/bin/bash"),
        home.path(),
        &["claude9", "type"],
        TIMEOUT,
    )
    .unwrap();
    assert_eq!(report.commands["claude9"], []);
    assert_eq!(
        report.commands["type"][..3],
        [
            alias_of("echo hijacked"),
            ShellEntry::Function { file: None },
            ShellEntry::Builtin,
        ]
    );
}

#[test]
fn starts_the_shell_with_a_minimal_environment() {
    let zshrc = r#"
if [[ -z $CARGO_MANIFEST_DIR && $SHELL == /bin/zsh && $TERM == xterm-256color
      && $LANG == en_US.UTF-8 && $LC_ALL == en_US.UTF-8
      && -n $USER && $USER == $LOGNAME && $PWD:A == $HOME:A ]]; then
  alias environment-ok=yes
fi
"#;
    let home = home_with(&[(".zshrc", zshrc)]);
    let report = probe(
        Path::new("/bin/zsh"),
        home.path(),
        &["environment-ok"],
        TIMEOUT,
    )
    .unwrap();
    assert_eq!(report.commands["environment-ok"], [alias_of("yes")]);
}

#[test]
fn startup_files_that_stop_early_for_dumb_terminals_are_read_in_full() {
    // A common snippet for Emacs TRAMP; a new terminal window never takes this branch.
    let zshrc = r#"[[ $TERM == "dumb" ]] && unsetopt zle && PS1='$ ' && return
alias claude2='echo old tool'
"#;
    let home = home_with(&[(".zshrc", zshrc)]);
    let report = probe(Path::new("/bin/zsh"), home.path(), &["claude2"], TIMEOUT).unwrap();
    assert_eq!(report.commands["claude2"], [alias_of("echo old tool")]);
}

#[test]
fn output_around_the_answer_does_not_hide_it() {
    let zshrc = r#"export PATH="$HOME/.local/bin:$PATH"
printf 'noise without a newline'
"#;
    let home = home_with(&[
        (".zshrc", zshrc),
        (".zlogout", "echo noise from .zlogout\n"),
    ]);
    let report = probe(Path::new("/bin/zsh"), home.path(), &["claude1"], TIMEOUT).unwrap();
    assert_eq!(
        report.commands["claude1"],
        [file_at(&home.path().join(".local/bin/claude1"))]
    );
}

#[test]
fn a_startup_file_that_exits_early_gives_an_incomplete_answer() {
    let home = home_with(&[(".zshrc", "echo garbage\nexit 3\n")]);
    let error = probe(Path::new("/bin/zsh"), home.path(), NAMES, TIMEOUT).unwrap_err();
    assert!(matches!(error, ProbeError::Incomplete), "{error:?}");
}

#[test]
fn gives_up_on_a_shell_that_hangs_while_starting() {
    let home = home_with(&[(".zshrc", "sleep 30\n")]);
    let started = Instant::now();
    let error = probe(
        Path::new("/bin/zsh"),
        home.path(),
        &["claude1"],
        Duration::from_secs(1),
    )
    .unwrap_err();
    assert!(
        matches!(error, ProbeError::Run(CommandError::TimedOut { .. })),
        "{error:?}"
    );
    assert!(started.elapsed() < Duration::from_secs(5));
}
