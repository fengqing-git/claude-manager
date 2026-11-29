//! Which configuration entries are dangerous: they make git run a program, read other
//! configuration or repositories, reach files outside the repository, or turn off one of
//! git's protections. Each entry's reason is in docs/git-guard.md; keep the two in sync.

use std::path::Path;

use crate::config::parse::NameParts;
use crate::config::value::{expand_path, parse_bool};
use crate::paths;

/// Where an entry is read, for rules that depend on where a path points.
#[derive(Debug, Clone, Copy)]
pub(crate) struct Context<'a> {
    /// The repository's git folder, which relative paths start from; `None` for files that
    /// are not a repository's own configuration.
    pub(crate) gitdir: Option<&'a Path>,
    /// The shared folder holding the file.
    pub(crate) folder: &'a Path,
    pub(crate) home: &'a Path,
}

#[derive(Debug, Clone, Copy)]
enum Subsection {
    Any,
    Prefix(&'static [u8]),
}

#[derive(Debug, Clone, Copy)]
enum Variable {
    Any,
    Is(&'static [u8]),
}

#[derive(Debug, Clone, Copy)]
enum When {
    Always,
    /// Unless the value is a boolean, which selects git's own behavior.
    NotBool,
    /// Unless the value is true: the setting is a protection.
    NotTrue,
    /// Unless the value is false.
    NotFalse,
    /// The value is a shell command (starts with `!`).
    ShellCommand,
    /// Any protocol policy except `never`.
    NotNever,
    /// A URL for the `ext::` or `fd::` transports, which run commands.
    CommandTransport,
    /// The subsection is such a URL (`url.<base>.insteadOf` rewrites to it).
    SubsectionCommandTransport,
    /// A path leading out of the shared folder, or one that can't be resolved.
    OutsideFolder,
    /// Lets a server send terminal control sequences.
    ControlCharacters,
}

#[derive(Debug, Clone, Copy)]
struct Rule {
    section: &'static [u8],
    subsection: Subsection,
    variable: Variable,
    when: When,
}

const fn rule(section: &'static [u8], variable: &'static [u8], when: When) -> Rule {
    Rule {
        section,
        subsection: Subsection::Any,
        variable: Variable::Is(variable),
        when,
    }
}

const fn grouped(
    section: &'static [u8],
    prefix: &'static [u8],
    variable: &'static [u8],
    when: When,
) -> Rule {
    Rule {
        section,
        subsection: Subsection::Prefix(prefix),
        variable: Variable::Is(variable),
        when,
    }
}

const fn whole(section: &'static [u8], when: When) -> Rule {
    Rule {
        section,
        subsection: Subsection::Any,
        variable: Variable::Any,
        when,
    }
}

use When::{
    Always, CommandTransport, ControlCharacters, NotBool, NotFalse, NotNever, NotTrue,
    OutsideFolder, ShellCommand, SubsectionCommandTransport,
};

/// Sections and variables are lowercase, as git stores them. A rule matches any subsection
/// unless it names a prefix: git ignores `core "x".editor`, so matching it costs nothing.
const RULES: &[Rule] = &[
    // Programs git runs.
    rule(b"core", b"fsmonitor", NotBool),
    rule(b"core", b"hookspath", Always),
    rule(b"core", b"sshcommand", Always),
    rule(b"core", b"gitproxy", Always),
    rule(b"core", b"askpass", Always),
    rule(b"core", b"editor", Always),
    rule(b"core", b"pager", Always),
    rule(b"core", b"alternaterefscommand", Always),
    rule(b"sequence", b"editor", Always),
    whole(b"pager", NotBool),
    rule(b"diff", b"external", Always),
    rule(b"diff", b"command", Always),
    rule(b"diff", b"textconv", Always),
    rule(b"difftool", b"cmd", Always),
    rule(b"difftool", b"path", Always),
    rule(b"mergetool", b"cmd", Always),
    rule(b"mergetool", b"path", Always),
    rule(b"merge", b"driver", Always),
    rule(b"filter", b"clean", Always),
    rule(b"filter", b"smudge", Always),
    rule(b"filter", b"process", Always),
    rule(b"credential", b"helper", Always),
    rule(b"gpg", b"program", Always),
    rule(b"gpg", b"defaultkeycommand", Always),
    whole(b"alias", Always),
    rule(b"hook", b"command", Always),
    rule(b"remote", b"uploadpack", Always),
    rule(b"remote", b"receivepack", Always),
    rule(b"remote", b"vcs", Always),
    rule(b"submodule", b"update", ShellCommand),
    rule(b"browser", b"cmd", Always),
    rule(b"browser", b"path", Always),
    rule(b"man", b"cmd", Always),
    rule(b"man", b"path", Always),
    rule(b"guitool", b"cmd", Always),
    rule(b"instaweb", b"httpd", Always),
    rule(b"instaweb", b"modulepath", Always),
    rule(b"interactive", b"difffilter", Always),
    rule(b"trailer", b"command", Always),
    rule(b"trailer", b"cmd", Always),
    rule(b"tar", b"command", Always),
    rule(b"imap", b"tunnel", Always),
    rule(b"sendemail", b"smtpserver", Always),
    rule(b"sendemail", b"sendmailcmd", Always),
    rule(b"sendemail", b"tocmd", Always),
    rule(b"sendemail", b"cccmd", Always),
    rule(b"sendemail", b"headercmd", Always),
    rule(b"svn", b"authorsprog", Always),
    rule(b"gc", b"recentobjectshook", Always),
    rule(b"lfs", b"standalonetransferagent", Always),
    grouped(b"lfs", b"customtransfer.", b"path", Always),
    grouped(b"lfs", b"customtransfer.", b"args", Always),
    grouped(b"lfs", b"extension.", b"clean", Always),
    grouped(b"lfs", b"extension.", b"smudge", Always),
    // Other configuration, repositories, and templates.
    rule(b"include", b"path", Always),
    rule(b"includeif", b"path", Always),
    rule(b"init", b"templatedir", Always),
    rule(b"core", b"worktree", OutsideFolder),
    rule(b"submodule", b"gitdir", OutsideFolder),
    // Files outside the repository.
    rule(b"commit", b"template", Always),
    rule(b"format", b"signaturefile", Always),
    rule(b"format", b"outputdirectory", Always),
    rule(b"http", b"cookiefile", Always),
    rule(b"http", b"savecookies", NotFalse),
    rule(b"gitcvs", b"logfile", Always),
    rule(b"gitcvs", b"dbname", Always),
    // Protections.
    rule(b"core", b"protecthfs", NotTrue),
    rule(b"core", b"protectntfs", NotTrue),
    rule(b"protocol", b"allow", NotNever),
    rule(b"remote", b"url", CommandTransport),
    rule(b"remote", b"pushurl", CommandTransport),
    rule(b"submodule", b"url", CommandTransport),
    rule(b"url", b"insteadof", SubsectionCommandTransport),
    rule(b"url", b"pushinsteadof", SubsectionCommandTransport),
    rule(b"http", b"sslverify", NotTrue),
    rule(b"http", b"sslcainfo", Always),
    rule(b"http", b"sslcapath", Always),
    rule(b"credential", b"protectprotocol", NotTrue),
    rule(b"credential", b"sanitizeprompt", NotTrue),
    rule(b"sideband", b"allowcontrolcharacters", ControlCharacters),
];

/// Whether git would do something dangerous with this entry. `name` and `value` are as
/// git stores them (see [`crate::config::parse::Entry`]).
pub(crate) fn is_dangerous(name: &[u8], value: Option<&[u8]>, context: &Context<'_>) -> bool {
    let Some(parts) = NameParts::split(name) else {
        return false;
    };
    RULES
        .iter()
        .filter(|rule| rule.matches(&parts))
        .any(|rule| rule.applies(&parts, value, context))
}

impl Rule {
    fn matches(&self, parts: &NameParts<'_>) -> bool {
        if parts.section != self.section {
            return false;
        }
        let subsection_matches = match self.subsection {
            Subsection::Any => true,
            Subsection::Prefix(prefix) => parts.subsection.is_some_and(|subsection| {
                subsection.len() >= prefix.len()
                    && subsection[..prefix.len()].eq_ignore_ascii_case(prefix)
            }),
        };
        let variable_matches = match self.variable {
            Variable::Any => true,
            Variable::Is(variable) => parts.variable == variable,
        };
        subsection_matches && variable_matches
    }

    fn applies(&self, parts: &NameParts<'_>, value: Option<&[u8]>, context: &Context<'_>) -> bool {
        match self.when {
            Always => true,
            NotBool => parse_bool(value).is_none(),
            NotTrue => parse_bool(value) != Some(true),
            NotFalse => parse_bool(value) != Some(false),
            ShellCommand => value.is_some_and(|value| value.starts_with(b"!")),
            NotNever => {
                !value.is_some_and(|value| value.trim_ascii().eq_ignore_ascii_case(b"never"))
            }
            CommandTransport => value.is_some_and(is_command_transport),
            SubsectionCommandTransport => parts.subsection.is_some_and(is_command_transport),
            OutsideFolder => leads_outside(value, context),
            ControlCharacters => !value.is_some_and(|value| {
                let value = value.trim_ascii();
                value.eq_ignore_ascii_case(b"color") || value.eq_ignore_ascii_case(b"false")
            }),
        }
    }
}

fn is_command_transport(url: &[u8]) -> bool {
    let url = url.trim_ascii_start();
    [&b"ext::"[..], b"fd::"]
        .iter()
        .any(|prefix| url.len() >= prefix.len() && url[..prefix.len()].eq_ignore_ascii_case(prefix))
}

fn leads_outside(value: Option<&[u8]>, context: &Context<'_>) -> bool {
    let (Some(value), Some(gitdir)) = (value, context.gitdir) else {
        return true;
    };
    match expand_path(value, gitdir, context.home) {
        Some(path) => !paths::is_inside(&path, context.folder),
        None => true,
    }
}

/// An entry's name for people, such as `core.fsmonitor` or `alias.st`.
pub(crate) fn display_name(name: &[u8]) -> String {
    String::from_utf8_lossy(name).into_owned()
}

#[cfg(test)]
mod tests;
