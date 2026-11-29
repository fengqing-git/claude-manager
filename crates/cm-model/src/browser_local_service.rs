use std::fmt;
use std::str::FromStr;

use serde::{Deserialize, Serialize};

use crate::ParseEnumError;

/// Fixed destinations of an account browser's explicitly permitted local services.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "lowercase")]
pub enum BrowserLocalServiceTarget {
    Guest,
    Host,
}

impl BrowserLocalServiceTarget {
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Guest => "guest",
            Self::Host => "host",
        }
    }

    pub const fn hostname(self) -> &'static str {
        match self {
            Self::Guest => "localhost",
            Self::Host => "host.cm.localhost",
        }
    }
}

impl FromStr for BrowserLocalServiceTarget {
    type Err = ParseEnumError;

    fn from_str(value: &str) -> Result<Self, Self::Err> {
        match value {
            "guest" => Ok(Self::Guest),
            "host" => Ok(Self::Host),
            _ => Err(ParseEnumError {
                kind: "browser local service target",
                value: value.to_owned(),
            }),
        }
    }
}

impl fmt::Display for BrowserLocalServiceTarget {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(self.as_str())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_fixed_target_names_are_accepted() {
        for value in ["", "HOST", "127.0.0.1", "10.0.0.1", "guest:3000", "*"] {
            assert!(value.parse::<BrowserLocalServiceTarget>().is_err());
            assert!(serde_json::from_value::<BrowserLocalServiceTarget>(value.into()).is_err());
        }
        for target in [
            BrowserLocalServiceTarget::Guest,
            BrowserLocalServiceTarget::Host,
        ] {
            assert_eq!(target.as_str().parse(), Ok(target));
            assert_eq!(serde_json::to_value(target).unwrap(), target.as_str());
        }
    }
}
