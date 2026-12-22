//! Results of `system.doctor`: one check for each thing that must be right for accounts to
//! work. People see the catalog text for `<id>.<outcome>`, filled in from `params`.

use std::collections::BTreeMap;
use std::fmt;

use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct Check {
    pub id: CheckId,
    pub status: CheckStatus,
    pub outcome: CheckOutcome,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub params: BTreeMap<String, String>,
    /// A command that fixes the problem, when there is one.
    #[serde(default)]
    pub fix: Option<String>,
}

impl Check {
    pub fn new(id: CheckId, status: CheckStatus, outcome: CheckOutcome) -> Self {
        Self {
            id,
            status,
            outcome,
            params: BTreeMap::new(),
            fix: None,
        }
    }

    #[must_use]
    pub fn with_param(mut self, key: &str, value: impl fmt::Display) -> Self {
        self.params.insert(key.to_owned(), value.to_string());
        self
    }

    #[must_use]
    pub fn with_fix(mut self, command: impl Into<String>) -> Self {
        self.fix = Some(command.into());
        self
    }

    /// The catalog key of this check's text.
    pub fn key(&self) -> String {
        format!("{}.{}", self.id, self.outcome)
    }
}

macro_rules! names {
    ($(#[$meta:meta])* $name:ident { $($(#[$variant_meta:meta])* $variant:ident = $text:literal,)+ }) => {
        $(#[$meta])*
        #[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
        #[cfg_attr(feature = "ts", derive(ts_rs::TS))]
        pub enum $name {
            $($(#[$variant_meta])* #[serde(rename = $text)] $variant,)+
        }

        impl $name {
            pub const ALL: &[$name] = &[$(Self::$variant,)+];

            pub fn as_str(self) -> &'static str {
                match self {
                    $(Self::$variant => $text,)+
                }
            }
        }

        impl fmt::Display for $name {
            fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
                f.write_str(self.as_str())
            }
        }
    };
}

names! {
    /// What is checked. Stable: clients may key on these.
    CheckId {
        Daemon = "daemon",
        DataDir = "data_dir",
        DiskSpace = "disk_space",
        /// One for each place accounts' disks are in outside the data folder (`params.path`).
        DiskLocation = "disk_location",
        Filevault = "filevault",
        /// One for each such place, on the Mac only (`params.path`).
        DiskLocationEncryption = "disk_location_encryption",
        Virtualization = "virtualization",
        VmHelper = "vm_helper",
        Shortcuts = "shortcuts",
        ShortcutsPath = "shortcuts_path",
        Keychain = "keychain",
        LinuxImage = "linux_image",
    }
}

names! {
    CheckStatus {
        Ok = "ok",
        /// Worth knowing; nothing to fix.
        Info = "info",
        /// Works, but should be fixed.
        Warning = "warning",
        /// Accounts can't work properly until this is fixed.
        Error = "error",
    }
}

names! {
    /// Which result a check came to; selects the text together with the check's id.
    CheckOutcome {
        Ok = "ok",
        Unreachable = "unreachable",
        VersionDiffers = "version_differs",
        Insecure = "insecure",
        WrongOwner = "wrong_owner",
        Unreadable = "unreadable",
        Low = "low",
        Critical = "critical",
        Unknown = "unknown",
        Off = "off",
        Unavailable = "unavailable",
        Missing = "missing",
        Unsigned = "unsigned",
        WrongEntitlements = "wrong_entitlements",
        NotInstalled = "not_installed",
        Broken = "broken",
        Conflict = "conflict",
        Shadowed = "shadowed",
        NotOnPath = "not_on_path",
        Denied = "denied",
        /// Files of deleted accounts wait there for the place to come back (`params.accounts`).
        Leftover = "leftover",
        Failed = "failed",
        NoAnswer = "no_answer",
    }
}

impl CheckId {
    /// Every outcome this check can come to.
    pub fn outcomes(self) -> &'static [CheckOutcome] {
        use CheckOutcome as O;
        match self {
            Self::Daemon => &[O::Ok, O::Unreachable, O::VersionDiffers],
            Self::DataDir => &[O::Ok, O::Insecure, O::WrongOwner, O::Unreadable],
            Self::DiskSpace => &[O::Ok, O::Low, O::Critical, O::Unknown],
            Self::DiskLocation => &[
                O::Ok,
                O::Low,
                O::Critical,
                O::Missing,
                O::Denied,
                O::Leftover,
                O::Unknown,
            ],
            Self::Filevault | Self::DiskLocationEncryption => &[O::Ok, O::Off, O::Unknown],
            Self::Virtualization => &[O::Ok, O::Unavailable, O::Unknown],
            Self::VmHelper => &[
                O::Ok,
                O::Missing,
                O::Unsigned,
                O::WrongEntitlements,
                O::Unknown,
            ],
            Self::Shortcuts => &[
                O::Ok,
                O::NotInstalled,
                O::Broken,
                O::Conflict,
                O::Shadowed,
                O::Unknown,
            ],
            Self::ShortcutsPath => &[O::Ok, O::NotOnPath, O::Unknown],
            Self::Keychain => &[O::Ok, O::Denied, O::Failed, O::NoAnswer],
            Self::LinuxImage => &[O::Ok, O::Missing],
        }
    }
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    #[test]
    fn checks_have_the_documented_shape() {
        let check = Check::new(CheckId::DiskSpace, CheckStatus::Warning, CheckOutcome::Low)
            .with_param("free", 25);
        assert_eq!(
            serde_json::to_value(&check).unwrap(),
            json!({"id": "disk_space", "status": "warning", "outcome": "low",
                   "params": {"free": "25"}, "fix": null})
        );
        assert_eq!(check.key(), "disk_space.low");
        let fixed = Check::new(
            CheckId::ShortcutsPath,
            CheckStatus::Warning,
            CheckOutcome::NotOnPath,
        )
        .with_fix("cm shortcuts install --add-to-path");
        let parsed: Check = serde_json::from_value(serde_json::to_value(&fixed).unwrap()).unwrap();
        assert_eq!(parsed, fixed);
    }

    #[test]
    fn every_check_can_succeed() {
        for id in CheckId::ALL {
            assert_eq!(id.outcomes().first(), Some(&CheckOutcome::Ok), "{id}");
        }
    }
}
