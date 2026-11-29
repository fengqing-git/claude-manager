use std::fmt;

use serde::{Deserialize, Serialize};

use crate::validation::ValidationError;

const MAX_TIMEZONE_LEN: usize = 64;

/// Time zone and locale applied inside an account's VM.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct Environment {
    pub timezone: Timezone,
    pub locale: Locale,
}

/// An IANA time zone name such as `Asia/Taipei`, in its canonical spelling.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS), ts(type = "string"))]
#[serde(try_from = "String", into = "String")]
pub struct Timezone(String);

impl Timezone {
    pub fn parse(input: &str) -> Result<Self, ValidationError> {
        let name = input.trim();
        let is_plausible = !name.is_empty()
            && name.len() <= MAX_TIMEZONE_LEN
            && name
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'/' | b'_' | b'-' | b'+'));
        if !is_plausible {
            return Err(ValidationError::Timezone {
                name: name.chars().take(MAX_TIMEZONE_LEN).collect(),
                source: None,
            });
        }
        let zone = jiff::tz::db()
            .get(name)
            .map_err(|source| ValidationError::Timezone {
                name: name.to_owned(),
                source: Some(source),
            })?;
        Ok(Self(zone.iana_name().unwrap_or(name).to_owned()))
    }

    /// Coordinated Universal Time, which needs no database lookup.
    pub fn utc() -> Self {
        Self("UTC".to_owned())
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }
}

/// A POSIX locale with UTF-8 encoding, such as `en_US.UTF-8` or `C.UTF-8`.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS), ts(type = "string"))]
#[serde(try_from = "String", into = "String")]
pub struct Locale(String);

impl Locale {
    pub const DEFAULT: &str = "en_US.UTF-8";

    /// Accepts `ll[_CC].UTF-8` or `C.UTF-8`; the encoding may be written `utf8` or `UTF-8`.
    pub fn parse(input: &str) -> Result<Self, ValidationError> {
        let text = input.trim();
        let invalid = || ValidationError::Locale(text.chars().take(32).collect());
        let (name, codeset) = text.split_once('.').ok_or_else(invalid)?;
        if !codeset.eq_ignore_ascii_case("utf-8") && !codeset.eq_ignore_ascii_case("utf8") {
            return Err(invalid());
        }
        if name != "C" && !is_language_territory(name) {
            return Err(invalid());
        }
        Ok(Self(format!("{name}.UTF-8")))
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }
}

fn is_language_territory(name: &str) -> bool {
    let (language, territory) = match name.split_once('_') {
        Some((language, territory)) => (language, Some(territory)),
        None => (name, None),
    };
    let is_language =
        (2..=3).contains(&language.len()) && language.bytes().all(|b| b.is_ascii_lowercase());
    let is_territory = territory.is_none_or(|territory| {
        (territory.len() == 2 && territory.bytes().all(|b| b.is_ascii_uppercase()))
            || (territory.len() == 3 && territory.bytes().all(|b| b.is_ascii_digit()))
    });
    is_language && is_territory
}

macro_rules! validated_string {
    ($name:ident) => {
        impl TryFrom<String> for $name {
            type Error = ValidationError;

            fn try_from(value: String) -> Result<Self, Self::Error> {
                Self::parse(&value)
            }
        }

        impl From<$name> for String {
            fn from(value: $name) -> Self {
                value.0
            }
        }

        impl fmt::Display for $name {
            fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
                f.write_str(&self.0)
            }
        }
    };
}

validated_string!(Timezone);
validated_string!(Locale);

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn time_zones_are_canonicalized() {
        assert_eq!(
            Timezone::parse("Asia/Taipei").unwrap().as_str(),
            "Asia/Taipei"
        );
        assert_eq!(
            Timezone::parse("asia/tokyo").unwrap().as_str(),
            "Asia/Tokyo"
        );
        assert_eq!(Timezone::parse("UTC").unwrap().as_str(), "UTC");
    }

    #[test]
    fn rejects_unknown_or_suspicious_time_zones() {
        for input in [
            "",
            "Mars/Olympus",
            "../../etc/passwd",
            "Asia/Taipei\nUTC",
            "UTC+8 hours",
            "Not/AZone",
        ] {
            assert!(Timezone::parse(input).is_err(), "{input:?}");
        }
    }

    #[test]
    fn locales_are_normalized() {
        assert_eq!(
            Locale::parse("en_US.UTF-8").unwrap().as_str(),
            "en_US.UTF-8"
        );
        assert_eq!(Locale::parse("zh_TW.utf8").unwrap().as_str(), "zh_TW.UTF-8");
        assert_eq!(Locale::parse("C.UTF-8").unwrap().as_str(), "C.UTF-8");
        assert_eq!(
            Locale::parse("es_419.UTF-8").unwrap().as_str(),
            "es_419.UTF-8"
        );
        assert_eq!(Locale::parse("de.UTF-8").unwrap().as_str(), "de.UTF-8");
    }

    #[test]
    fn rejects_malformed_locales() {
        for input in [
            "en_US",
            "en_US.ISO-8859-1",
            "EN_us.UTF-8",
            "e.UTF-8",
            "en_USA.UTF-8",
            "",
        ] {
            assert!(Locale::parse(input).is_err(), "{input:?}");
        }
    }
}
