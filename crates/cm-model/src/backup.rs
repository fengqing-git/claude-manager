use std::fmt;

use secrecy::{ExposeSecret, SecretString};
use serde::de::{self, Deserializer, Visitor};
use serde::{Deserialize, Serialize, Serializer};

use crate::validation::{BackupPasswordProblem, ValidationError};

/// The password that encrypts a settings backup.
///
/// Serialized in clear only to travel from a client to the daemon over the private socket.
/// Neither `Debug` nor a decoding error ever shows it.
#[derive(Clone)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS), ts(type = "string"))]
pub struct BackupPassword(SecretString);

impl BackupPassword {
    /// Fewest characters a new backup's password may have.
    pub const MIN_CHARS: usize = 12;
    /// Most bytes any backup password may have.
    pub const MAX_BYTES: usize = 1024;

    /// Checks the password for a new backup.
    pub fn validate_new(&self) -> Result<(), ValidationError> {
        self.validate()?;
        if self.0.expose_secret().chars().count() < Self::MIN_CHARS {
            return Err(ValidationError::BackupPassword(
                BackupPasswordProblem::TooShort,
            ));
        }
        Ok(())
    }

    /// Checks only what any password must satisfy, for opening an existing backup.
    pub fn validate(&self) -> Result<(), ValidationError> {
        if self.0.expose_secret().len() > Self::MAX_BYTES {
            return Err(ValidationError::BackupPassword(
                BackupPasswordProblem::TooLong,
            ));
        }
        Ok(())
    }

    pub fn secret(&self) -> &SecretString {
        &self.0
    }
}

impl From<SecretString> for BackupPassword {
    fn from(secret: SecretString) -> Self {
        Self(secret)
    }
}

impl From<String> for BackupPassword {
    fn from(text: String) -> Self {
        Self(text.into())
    }
}

impl fmt::Debug for BackupPassword {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("BackupPassword([REDACTED])")
    }
}

impl Serialize for BackupPassword {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.serialize_str(self.0.expose_secret())
    }
}

impl<'de> Deserialize<'de> for BackupPassword {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        // Asking for any value lets the visitor reject numbers and booleans itself; a typed
        // request would make the decoder quote the offending value in its error.
        deserializer.deserialize_any(PasswordVisitor)
    }
}

struct PasswordVisitor;

impl PasswordVisitor {
    fn not_a_string<E: de::Error>() -> E {
        E::custom("the password must be a string")
    }
}

impl Visitor<'_> for PasswordVisitor {
    type Value = BackupPassword;

    fn expecting(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("a password")
    }

    fn visit_str<E: de::Error>(self, value: &str) -> Result<Self::Value, E> {
        Ok(BackupPassword(SecretString::from(value)))
    }

    fn visit_string<E: de::Error>(self, value: String) -> Result<Self::Value, E> {
        Ok(BackupPassword(SecretString::from(value)))
    }

    fn visit_bool<E: de::Error>(self, _value: bool) -> Result<Self::Value, E> {
        Err(Self::not_a_string())
    }

    fn visit_i64<E: de::Error>(self, _value: i64) -> Result<Self::Value, E> {
        Err(Self::not_a_string())
    }

    fn visit_u64<E: de::Error>(self, _value: u64) -> Result<Self::Value, E> {
        Err(Self::not_a_string())
    }

    fn visit_i128<E: de::Error>(self, _value: i128) -> Result<Self::Value, E> {
        Err(Self::not_a_string())
    }

    fn visit_u128<E: de::Error>(self, _value: u128) -> Result<Self::Value, E> {
        Err(Self::not_a_string())
    }

    fn visit_f64<E: de::Error>(self, _value: f64) -> Result<Self::Value, E> {
        Err(Self::not_a_string())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn password(text: &str) -> BackupPassword {
        BackupPassword::from(text.to_owned())
    }

    #[test]
    fn new_backups_need_twelve_characters() {
        assert!(password("short").validate_new().is_err());
        assert!(password("elevenchars").validate_new().is_err());
        assert!(password("twelve chars").validate_new().is_ok());
        assert!(password("密碼密碼密碼密碼密碼密碼").validate_new().is_ok());
        assert!(password("short").validate().is_ok());
        let long = password(&"x".repeat(BackupPassword::MAX_BYTES + 1));
        assert!(long.validate().is_err());
        assert!(long.validate_new().is_err());
    }

    #[test]
    fn never_shows_the_password() {
        let secret = password("correct horse battery");
        assert_eq!(format!("{secret:?}"), "BackupPassword([REDACTED])");
        let error = password("x").validate_new().unwrap_err();
        assert!(!error.to_string().contains('x'), "{error}");
    }

    #[test]
    fn travels_as_a_plain_string() {
        let json = serde_json::to_string(&password("correct horse battery")).unwrap();
        assert_eq!(json, "\"correct horse battery\"");
        let parsed: BackupPassword = serde_json::from_str(&json).unwrap();
        assert_eq!(parsed.secret().expose_secret(), "correct horse battery");
    }

    #[test]
    fn decoding_errors_never_quote_the_value() {
        for json in ["4815162342", "-4815162342", "48151623.42", "true"] {
            let error = serde_json::from_str::<BackupPassword>(json).unwrap_err();
            let message = error.to_string();
            assert!(!message.contains("4815162342"), "{message}");
            assert!(!message.contains("48151623"), "{message}");
            assert!(message.contains("must be a string"), "{message}");
        }
    }
}
