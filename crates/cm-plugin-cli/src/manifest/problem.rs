//! What the store finds wrong with a manifest: a stable code and where, as a JSON Pointer into
//! `cm-plugin.json` (`""` is the whole document). The codes and pointers are the store's own, so
//! what `cm-plugin check` says is what an upload would say. [`Detail`] is ours: what a person
//! needs to fix it.

use serde::{Serialize, Serializer};

/// At most this many problems are reported for one manifest.
pub const MAX_PROBLEMS: usize = 50;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Code {
    TooLarge,
    NotJson,
    DuplicateKey,
    WrongType,
    Missing,
    UnknownField,
    Empty,
    TooMany,
    TooLong,
    InvalidCharacters,
    Duplicate,
    UnsupportedSchema,
    UnsupportedApi,
    InvalidSlug,
    InvalidVersion,
    InvalidKind,
    InvalidLanguage,
    UnknownLocale,
    InvalidPath,
    WrongFolder,
    WrongFileType,
    UnknownScope,
    InvalidHost,
    UnknownPlacement,
    InvalidId,
    UnknownCategory,
    InvalidPackage,
    BuildMismatch,
    NotAccountKind,
    NativeNeedsRust,
    NetworkWithoutDomains,
    MissingFile,
    NativeNotAllowed,
    ScopeNotAllowed,
    MinAppTooLow,
    InvalidSvg,
}

impl Code {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::TooLarge => "too_large",
            Self::NotJson => "not_json",
            Self::DuplicateKey => "duplicate_key",
            Self::WrongType => "wrong_type",
            Self::Missing => "missing",
            Self::UnknownField => "unknown_field",
            Self::Empty => "empty",
            Self::TooMany => "too_many",
            Self::TooLong => "too_long",
            Self::InvalidCharacters => "invalid_characters",
            Self::Duplicate => "duplicate",
            Self::UnsupportedSchema => "unsupported_schema",
            Self::UnsupportedApi => "unsupported_api",
            Self::InvalidSlug => "invalid_slug",
            Self::InvalidVersion => "invalid_version",
            Self::InvalidKind => "invalid_kind",
            Self::InvalidLanguage => "invalid_language",
            Self::UnknownLocale => "unknown_locale",
            Self::InvalidPath => "invalid_path",
            Self::WrongFolder => "wrong_folder",
            Self::WrongFileType => "wrong_file_type",
            Self::UnknownScope => "unknown_scope",
            Self::InvalidHost => "invalid_host",
            Self::UnknownPlacement => "unknown_placement",
            Self::InvalidId => "invalid_id",
            Self::UnknownCategory => "unknown_category",
            Self::InvalidPackage => "invalid_package",
            Self::BuildMismatch => "build_mismatch",
            Self::NotAccountKind => "not_account_kind",
            Self::NativeNeedsRust => "native_needs_rust",
            Self::NetworkWithoutDomains => "network_without_domains",
            Self::MissingFile => "missing_file",
            Self::NativeNotAllowed => "native_not_allowed",
            Self::ScopeNotAllowed => "scope_not_allowed",
            Self::MinAppTooLow => "min_app_too_low",
            Self::InvalidSvg => "invalid_svg",
        }
    }
}

impl Serialize for Code {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.serialize_str(self.as_str())
    }
}

/// What a person needs to fix a problem that its code and pointer do not say.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Detail {
    /// The fields or languages an object should not have.
    Names(Vec<String>),
    /// The first character a text may not hold, and where (1-based) in a file.
    Character {
        character: char,
        line: usize,
        column: usize,
    },
    /// How long a text or list is, and how long it may be.
    Count { found: usize, max: usize },
    /// The whole numbers a field takes.
    Range { min: u64, max: u64 },
    /// Why an SVG icon is refused.
    Svg(crate::svg::SvgError),
    /// The file a description is, when it is not UTF-8 or too large.
    NotText,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Problem {
    pub code: Code,
    /// A JSON Pointer made only of the schema's field names and list indices.
    pub path: String,
    pub detail: Option<Detail>,
}

impl Problem {
    pub fn new(code: Code, path: impl Into<String>) -> Self {
        Self {
            code,
            path: path.into(),
            detail: None,
        }
    }

    pub fn with(mut self, detail: Detail) -> Self {
        self.detail = Some(detail);
        self
    }
}
