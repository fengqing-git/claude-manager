use cm_model::{Environment, Locale, Timezone, ValidationError};

#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct BrowserRegional {
    pub(super) language: String,
    pub(super) timezone: String,
}

pub(super) fn from_environment(
    environment: &Environment,
) -> Result<BrowserRegional, ValidationError> {
    Ok(BrowserRegional {
        language: language(environment.locale.as_str())?,
        timezone: timezone(environment.timezone.as_str())?,
    })
}

fn language(value: &str) -> Result<String, ValidationError> {
    let locale = Locale::parse(value)?;
    let name = locale
        .as_str()
        .strip_suffix(".UTF-8")
        .ok_or_else(|| ValidationError::Locale(value.chars().take(32).collect()))?;
    // The POSIX C locale reads as US English.
    Ok(if name == "C" {
        "en-US".to_owned()
    } else {
        name.replace('_', "-")
    })
}

fn timezone(value: &str) -> Result<String, ValidationError> {
    Ok(Timezone::parse(value)?.as_str().to_owned())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn language_preserves_explicit_language_and_territory_without_guessing_script() {
        for (locale, expected) in [
            ("en_US.UTF-8", "en-US"),
            ("zh_TW.UTF-8", "zh-TW"),
            ("zh_HK.utf8", "zh-HK"),
            ("zh_CN.UTF-8", "zh-CN"),
            ("es_419.UTF-8", "es-419"),
            ("ast_ES.UTF-8", "ast-ES"),
            ("de.UTF-8", "de"),
            ("sr_RS.UTF-8", "sr-RS"),
            (" en_GB.uTf8 ", "en-GB"),
        ] {
            assert_eq!(language(locale).unwrap(), expected, "{locale}");
        }
    }

    #[test]
    fn c_locale_uses_the_existing_account_default_without_accepting_posix_aliases() {
        assert_eq!(language("C.UTF-8").unwrap(), "en-US");
        assert_eq!(language("C.utf8").unwrap(), "en-US");
        for value in ["C", "POSIX", "POSIX.UTF-8", "c.UTF-8"] {
            assert!(language(value).is_err(), "{value}");
        }
    }

    #[test]
    fn unsupported_scripts_modifiers_and_malformed_locale_data_fail_closed() {
        for value in [
            "sr_Latn_RS.UTF-8",
            "sr_RS.UTF-8@latin",
            "sr_RS@latin.UTF-8",
            "zh-Hant-TW",
            "en-US.UTF-8",
            "EN_us.UTF-8",
            "en_USA.UTF-8",
            "en_US.ISO-8859-1",
            "en_US.UTF-8,zh_TW.UTF-8",
            "en_US.UTF-8\nC.UTF-8",
            "en_4190.UTF-8",
            "",
        ] {
            assert!(language(value).is_err(), "{value:?}");
        }
    }

    #[test]
    fn timezone_keeps_valid_iana_rules_including_daylight_saving_zones() {
        for value in ["UTC", "Asia/Taipei", "America/New_York", "Europe/Berlin"] {
            assert_eq!(timezone(value).unwrap(), value);
        }
        assert_eq!(timezone("asia/tokyo").unwrap(), "Asia/Tokyo");
        for value in [
            "Mars/Base",
            "../../etc/passwd",
            "UTC+8 hours",
            "Asia/Taipei\nUTC",
            "",
        ] {
            assert!(timezone(value).is_err(), "{value:?}");
        }
    }

    #[test]
    fn normalization_is_deterministic_and_does_not_change_the_stored_environment() {
        let environment = Environment {
            locale: Locale::parse("zh_TW.UTF-8").unwrap(),
            timezone: Timezone::parse("Asia/Taipei").unwrap(),
        };
        let before = environment.clone();
        let expected = BrowserRegional {
            language: "zh-TW".to_owned(),
            timezone: "Asia/Taipei".to_owned(),
        };
        assert_eq!(from_environment(&environment).unwrap(), expected);
        assert_eq!(from_environment(&environment).unwrap(), expected);
        assert_eq!(environment, before);
    }
}
