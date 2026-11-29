//! Why `--prepare-install` refused a folder. The helper exits with `reason * 100 + up`, where `up`
//! says how many folders above the chosen one the refused folder is (0 is the chosen folder), so
//! the setup program names that folder and says what to do without reading the helper's output.

use std::fmt;
use std::io;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Reason {
    NotAdministrator = 1,
    NotLocalPath = 2,
    PathTooLong = 3,
    AmbiguousName = 4,
    DriveMissing = 5,
    DriveAlias = 6,
    NotFixedDrive = 7,
    NoPermissions = 8,
    Link = 9,
    NotFolder = 10,
    ChangeableByOthers = 11,
    ForeignOwner = 12,
    NotEmpty = 13,
    InUse = 14,
    AccessDenied = 15,
    UnsupportedPermissions = 16,
}

impl Reason {
    pub const ALL: [Self; 16] = [
        Self::NotAdministrator,
        Self::NotLocalPath,
        Self::PathTooLong,
        Self::AmbiguousName,
        Self::DriveMissing,
        Self::DriveAlias,
        Self::NotFixedDrive,
        Self::NoPermissions,
        Self::Link,
        Self::NotFolder,
        Self::ChangeableByOthers,
        Self::ForeignOwner,
        Self::NotEmpty,
        Self::InUse,
        Self::AccessDenied,
        Self::UnsupportedPermissions,
    ];

    pub fn name(self) -> &'static str {
        match self {
            Self::NotAdministrator => "not_administrator",
            Self::NotLocalPath => "not_local_path",
            Self::PathTooLong => "path_too_long",
            Self::AmbiguousName => "ambiguous_name",
            Self::DriveMissing => "drive_missing",
            Self::DriveAlias => "drive_alias",
            Self::NotFixedDrive => "not_fixed_drive",
            Self::NoPermissions => "no_permissions",
            Self::Link => "link",
            Self::NotFolder => "not_folder",
            Self::ChangeableByOthers => "changeable_by_others",
            Self::ForeignOwner => "foreign_owner",
            Self::NotEmpty => "not_empty",
            Self::InUse => "in_use",
            Self::AccessDenied => "access_denied",
            Self::UnsupportedPermissions => "unsupported_permissions",
        }
    }

    /// What a Windows error from creating or opening a folder of the path means for the person.
    pub fn of_os_error(code: i32) -> Option<Self> {
        match code {
            // ERROR_ACCESS_DENIED, also returned for a folder that is being deleted.
            5 => Some(Self::AccessDenied),
            // ERROR_SHARING_VIOLATION, ERROR_LOCK_VIOLATION
            32 | 33 => Some(Self::InUse),
            // ERROR_PATH_NOT_FOUND, ERROR_INVALID_DRIVE, ERROR_NOT_READY, ERROR_BAD_NETPATH
            3 | 15 | 21 | 53 => Some(Self::DriveMissing),
            // ERROR_DIRECTORY
            267 => Some(Self::NotFolder),
            _ => None,
        }
    }
}

#[derive(Debug)]
pub struct Refusal {
    pub reason: Reason,
    pub up: usize,
    source: io::Error,
}

impl Refusal {
    pub fn error(reason: Reason, up: usize, source: io::Error) -> io::Error {
        io::Error::new(source.kind(), Self { reason, up, source })
    }

    pub fn of(error: &io::Error) -> Option<&Self> {
        error.get_ref()?.downcast_ref()
    }

    pub fn exit_code(&self) -> i32 {
        self.reason as i32 * 100 + self.up.min(99) as i32
    }
}

impl fmt::Display for Refusal {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(formatter, "{} (", self.source)?;
        if let Some(code) = self.source.raw_os_error() {
            write!(formatter, "Windows error {code}; ")?;
        }
        write!(formatter, "refusal {}, {} up)", self.reason.name(), self.up)
    }
}

impl std::error::Error for Refusal {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        Some(&self.source)
    }
}

/// Classifies `error` as a refusal of the folder `up` levels above the chosen one, unless it
/// already is one; a Windows error without a known meaning stays as it is.
pub fn at(up: usize, error: io::Error) -> io::Error {
    if Refusal::of(&error).is_some() {
        return error;
    }
    match error.raw_os_error().and_then(Reason::of_os_error) {
        Some(reason) => Refusal::error(reason, up, error),
        None => error,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn exit_codes_carry_the_reason_and_the_refused_folder() {
        let refusal = |reason, up| {
            Refusal::of(&Refusal::error(reason, up, io::Error::other("x")))
                .expect("refusal")
                .exit_code()
        };
        assert_eq!(refusal(Reason::ChangeableByOthers, 1), 1101);
        assert_eq!(refusal(Reason::NotEmpty, 0), 1300);
        assert_eq!(refusal(Reason::NoPermissions, 2), 802);
        assert_eq!(refusal(Reason::Link, 150), 999);
        for (index, reason) in Reason::ALL.iter().enumerate() {
            assert_eq!(*reason as usize, index + 1, "{}", reason.name());
            assert!(refusal(*reason, 0) >= 100, "never 0, 1 or 2");
        }
    }

    #[test]
    fn windows_errors_map_to_what_the_person_can_do() {
        assert_eq!(Reason::of_os_error(5), Some(Reason::AccessDenied));
        assert_eq!(Reason::of_os_error(32), Some(Reason::InUse));
        assert_eq!(Reason::of_os_error(21), Some(Reason::DriveMissing));
        assert_eq!(Reason::of_os_error(267), Some(Reason::NotFolder));
        assert_eq!(Reason::of_os_error(87), None);
        let classified = at(2, io::Error::from_raw_os_error(32));
        let refusal = Refusal::of(&classified).expect("refusal");
        assert_eq!((refusal.reason, refusal.up), (Reason::InUse, 2));
        assert!(Refusal::of(&at(0, io::Error::from_raw_os_error(87))).is_none());
        let kept = at(3, Refusal::error(Reason::Link, 1, io::Error::other("x")));
        assert_eq!(Refusal::of(&kept).expect("kept").up, 1);
    }

    #[test]
    fn the_message_keeps_the_original_text_and_names_the_reason() {
        let error = Refusal::error(
            Reason::ChangeableByOthers,
            1,
            io::Error::other("installed path is writable outside administrators"),
        );
        let text = error.to_string();
        assert!(text.starts_with("installed path is writable outside administrators"));
        assert!(
            text.contains("refusal changeable_by_others, 1 up"),
            "{text}"
        );
    }
}
