//! How a repeated profile check reaches the log: fixed rule names, well-known and capability
//! SIDs by name, and a place as at most two folder names below the copy, with any name that
//! could be a site, a person or an account replaced. No path, user name or account SID.

use std::ffi::OsStr;
use std::path::{Component, Path};

use super::profile_check::{Accounts, NETWORK_SANDBOX, Report, Rule};

const TARGET: &str = "cm_browser_profile_diagnostic";

const WELL_KNOWN: &[(&str, &str)] = &[
    ("S-1-1-0", "everyone"),
    ("S-1-2-0", "local"),
    ("S-1-2-1", "console_logon"),
    ("S-1-3-0", "creator_owner"),
    ("S-1-3-1", "creator_group"),
    ("S-1-3-4", "owner_rights"),
    ("S-1-5-2", "network"),
    ("S-1-5-3", "batch"),
    ("S-1-5-4", "interactive"),
    ("S-1-5-6", "service"),
    ("S-1-5-7", "anonymous"),
    ("S-1-5-10", "principal_self"),
    ("S-1-5-11", "authenticated_users"),
    ("S-1-5-12", "restricted"),
    ("S-1-5-13", "terminal_server_user"),
    ("S-1-5-14", "remote_interactive_logon"),
    ("S-1-5-15", "this_organization"),
    ("S-1-5-18", "system"),
    ("S-1-5-19", "local_service"),
    ("S-1-5-20", "network_service"),
    ("S-1-5-32-544", "administrators"),
    ("S-1-5-32-545", "users"),
    ("S-1-5-32-546", "guests"),
    ("S-1-5-32-547", "power_users"),
    ("S-1-5-32-551", "backup_operators"),
    ("S-1-5-32-555", "remote_desktop_users"),
    ("S-1-5-32-568", "iis_iusrs"),
    ("S-1-5-113", "local_account"),
    ("S-1-5-114", "local_administrator_account"),
    (
        "S-1-5-80-956008885-3418522649-1831038044-1853292631-2271478464",
        "trusted_installer",
    ),
    ("S-1-15-2-1", "all_application_packages"),
    ("S-1-15-2-2", "all_restricted_application_packages"),
    ("S-1-5-84-0-0-0-0-0", "user_mode_drivers"),
];

/// At most the first two names of `relative`; `.` for the copy's own folder.
pub(crate) fn location(relative: &Path) -> String {
    let names: Vec<_> = relative
        .components()
        .filter_map(|component| match component {
            Component::Normal(name) => Some(hint(name)),
            _ => None,
        })
        .take(2)
        .collect();
    if names.is_empty() {
        ".".into()
    } else {
        names.join("/")
    }
}

/// Chromium's own folder names stay; a name like a site origin (`https_example.com_0`, a
/// version, `%SystemDrive%`) or an address becomes `<site>`, anything else unusual `<name>`.
fn hint(name: &OsStr) -> String {
    let Some(text) = name.to_str() else {
        return "<name>".into();
    };
    if text.contains(['_', '.', '%', '@']) {
        "<site>".into()
    } else if !text.is_empty()
        && text.len() <= 64
        && text
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || b" -".contains(&byte))
    {
        text.to_owned()
    } else {
        "<name>".into()
    }
}

/// Who a SID is, without ever writing the SID of an account.
pub(crate) fn sid_kind(sid: &str, accounts: &Accounts<'_>) -> String {
    if sid == accounts.user {
        return "user".into();
    }
    if accounts.daemon == Some(sid) {
        return "daemon_user".into();
    }
    if sid == NETWORK_SANDBOX {
        return "capability:lpacChromeNetworkSandbox".into();
    }
    if let Some((name, _)) = accounts.capabilities.iter().find(|(_, known)| known == sid) {
        return format!("capability:{name}");
    }
    if let Some((_, name)) = WELL_KNOWN.iter().find(|(known, _)| *known == sid) {
        return format!("well_known:{name}");
    }
    let kind = [
        ("S-1-15-3-", "capability"),
        ("S-1-15-2-", "app_container"),
        ("S-1-5-80-", "service"),
        ("S-1-5-5-", "logon_session"),
        ("S-1-16-", "integrity_label"),
    ]
    .into_iter()
    .find(|(prefix, _)| sid.starts_with(prefix))
    .map_or("other", |(_, kind)| kind);
    kind.into()
}

/// The tokens around the check, compared with the owner of the copy's folder.
pub(crate) struct Tokens<'a> {
    pub core_user: Option<&'a str>,
    pub daemon_user: Option<&'a str>,
    /// TokenElevationType: `default`, `full`, `limited` or `unknown`.
    pub elevation: &'static str,
    /// TokenElevation: `yes`, `no` or `unknown`.
    pub elevated: &'static str,
}

fn compare(user: Option<&str>, owner: Option<&str>) -> &'static str {
    match (user, owner) {
        (Some(user), Some(owner)) if user == owner => "same",
        (Some(_), Some(_)) => "different",
        _ => "unknown",
    }
}

macro_rules! failed {
    ($rule:literal, $at:expr, $common:expr $(, $($field:tt)+)?) => {
        tracing::warn!(
            target: TARGET,
            rule = %$rule,
            $($($field)+,)?
            at = %$at,
            core_user = %$common.0,
            daemon_user = %$common.1,
            elevation = %$common.2,
            elevated = %$common.3,
            "the browser profile copy fails the core's check here"
        )
    };
}

/// One warning naming the first rule broken, or that none is now.
pub(crate) fn log(report: &Report, tokens: &Tokens<'_>) {
    let owner = report.root_owner.as_deref();
    let common = (
        compare(tokens.core_user, owner),
        compare(tokens.daemon_user, owner),
        tokens.elevation,
        tokens.elevated,
    );
    let Some(finding) = &report.finding else {
        tracing::warn!(
            target: TARGET,
            rule = %"none",
            files = report.files,
            core_user = %common.0,
            daemon_user = %common.1,
            elevation = %common.2,
            elevated = %common.3,
            "the browser profile copy passes the core's checks now"
        );
        return;
    };
    let at = &finding.at;
    match &finding.rule {
        Rule::PathForm => failed!("path_form", at, common),
        Rule::ReparseParent { depth } => failed!("reparse_parent", at, common, depth),
        Rule::ParentAttributes { depth, os_error } => {
            failed!("parent_attributes", at, common, depth, os_error);
        }
        Rule::LongPath { length } => failed!("long_path", at, common, length),
        Rule::Attributes { os_error } => failed!("attributes", at, common, os_error),
        Rule::Open { os_error } => failed!("open", at, common, os_error),
        Rule::ReparseEntry => failed!("reparse_entry", at, common),
        Rule::KindChanged => failed!("kind_changed", at, common),
        Rule::HardLink { links } => failed!("hard_link", at, common, links),
        Rule::Security { os_error } => failed!("security", at, common, os_error),
        Rule::MissingSecurity => failed!("missing_owner_or_dacl", at, common),
        Rule::Owner { sid_kind } => failed!("owner", at, common, sid_kind = %sid_kind),
        Rule::AceType { ace_type } => failed!("ace_type", at, common, ace_type),
        Rule::ForeignWriteAce { sid_kind, mask } => {
            let mask = format!("{mask:#x}");
            failed!("foreign_write_ace", at, common, sid_kind = %sid_kind, mask = %mask);
        }
        Rule::TooManyFiles { count } => failed!("too_many_files", at, common, count),
        Rule::TooManyEntries { count } => failed!("too_many_entries", at, common, count),
        Rule::Enumeration { os_error } => failed!("enumeration", at, common, os_error),
    }
}
