use std::net::IpAddr;

use serde::{Deserialize, Serialize};

use crate::{Timezone, ValidationError};

/// A user correction applies only to the explicitly named public exit address.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase", try_from = "Value", into = "Value")]
pub struct ProxyLocationOverride {
    pub exit_ip: String,
    pub country: String,
    pub country_code: Option<String>,
    pub region: Option<String>,
    pub city: String,
    pub timezone: Option<String>,
}

#[derive(Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct Value {
    exit_ip: String,
    country: String,
    country_code: Option<String>,
    region: Option<String>,
    city: String,
    timezone: Option<String>,
}

impl ProxyLocationOverride {
    pub fn validate(&self) -> Result<(), ValidationError> {
        let ip = self
            .exit_ip
            .parse::<IpAddr>()
            .map_err(|_| ValidationError::ProxyLocation)?;
        if ip.is_unspecified()
            || ip.is_loopback()
            || ip.is_multicast()
            || !label(&self.country)
            || !label(&self.city)
            || self.region.as_ref().is_some_and(|value| !label(value))
            || self.country_code.as_ref().is_some_and(|value| {
                value.len() != 2 || !value.bytes().all(|byte| byte.is_ascii_uppercase())
            })
            || self
                .timezone
                .as_ref()
                .is_some_and(|value| Timezone::parse(value).is_err())
        {
            return Err(ValidationError::ProxyLocation);
        }
        Ok(())
    }
}

fn label(value: &str) -> bool {
    !value.trim().is_empty() && value.len() <= 160 && !value.chars().any(char::is_control)
}

impl TryFrom<Value> for ProxyLocationOverride {
    type Error = ValidationError;

    fn try_from(value: Value) -> Result<Self, Self::Error> {
        let value = Self {
            exit_ip: value.exit_ip,
            country: value.country,
            country_code: value.country_code,
            region: value.region,
            city: value.city,
            timezone: value.timezone,
        };
        value.validate()?;
        Ok(value)
    }
}

impl From<ProxyLocationOverride> for Value {
    fn from(value: ProxyLocationOverride) -> Self {
        Self {
            exit_ip: value.exit_ip,
            country: value.country,
            country_code: value.country_code,
            region: value.region,
            city: value.city,
            timezone: value.timezone,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn corrections_validate_ip_labels_and_real_timezone_names() {
        let good = serde_json::json!({"exitIp":"216.36.124.138","country":"United States",
            "countryCode":"US","region":"Illinois","city":"Chicago","timezone":"America/Chicago"});
        let parsed: ProxyLocationOverride = serde_json::from_value(good.clone()).expect("valid");
        assert_eq!(serde_json::to_value(parsed).expect("json"), good);
        for (field, invalid) in [
            ("exitIp", "bad-ip"),
            ("city", "\n"),
            ("countryCode", "USA"),
            ("timezone", "America/Unknown"),
        ] {
            let mut value = good.clone();
            value[field] = invalid.into();
            assert!(serde_json::from_value::<ProxyLocationOverride>(value).is_err());
        }
    }
}
