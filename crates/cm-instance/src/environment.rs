//! Linux's time zone and locale. Set over SSH and kept on Linux's own disk;
//! applied again at every boot, so a change made while Linux was stopped (or by
//! a daemon that restarted since) still arrives.
//!
//! cloud-init does not set the locale (see `cm_vm::seed`): Debian builds only the
//! locales `/etc/locale.gen` enables, so the locale is enabled and generated here
//! first. Enabling it there also keeps it across glibc updates, which regenerate.

#[cfg(any(windows, test))]
mod windows;

use std::time::Duration;

use cm_guest::{ExitStatus, GuestClient, RunOpts};

use crate::error::{InstanceError, Result, excerpt};
use crate::machine::Machine;
use crate::runtime::Inner;

const SCRIPT_TIMEOUT: Duration = Duration::from_secs(120);
const MAX_TIMEZONE_LEN: usize = 64;
/// Exit codes of the script for settings Linux does not know.
const UNKNOWN_TIMEZONE: u32 = 3;
const UNSUPPORTED_LOCALE: u32 = 4;

/// The account's time zone (IANA name) and locale (`ll[_CC].UTF-8` or `C.UTF-8`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Environment {
    pub timezone: String,
    pub locale: String,
}

impl Environment {
    /// Both settings, checked before anything reaches Linux.
    pub(crate) fn new(timezone: &str, locale: &str) -> Result<Self> {
        if !is_timezone(timezone) {
            return Err(InstanceError::InvalidTimezone(excerpt(timezone)));
        }
        if !is_locale(locale) {
            return Err(InstanceError::InvalidLocale(excerpt(locale)));
        }
        Ok(Self {
            timezone: timezone.to_owned(),
            locale: locale.to_owned(),
        })
    }
}

/// Applies the current settings unless Linux already has them. One at a time,
/// reading the settings under the lock, so the newest always ends up applied.
pub(crate) async fn apply_current(inner: &Inner, machine: &Machine) -> Result<()> {
    let _applying = inner.environment_lock.lock().await;
    let (timezone, locale) = {
        let settings = inner.settings.lock();
        (settings.timezone.clone(), settings.locale.clone())
    };
    let environment = Environment::new(&timezone, &locale)?;
    let client = machine.connected_client().await?;
    apply(&client, &environment).await?;
    tracing::info!(instance = %inner.spec.id, %timezone, %locale, "time zone and locale in place");
    Ok(())
}

async fn apply(client: &GuestClient, environment: &Environment) -> Result<()> {
    let options = RunOpts {
        sudo: true,
        timeout: SCRIPT_TIMEOUT,
        ..RunOpts::default()
    };
    let output = client.run(&script(environment), options).await?;
    match &output.status {
        ExitStatus::Code(0) => Ok(()),
        ExitStatus::Code(UNKNOWN_TIMEZONE) => {
            Err(InstanceError::InvalidTimezone(environment.timezone.clone()))
        }
        ExitStatus::Code(UNSUPPORTED_LOCALE) => {
            Err(InstanceError::InvalidLocale(environment.locale.clone()))
        }
        status => Err(InstanceError::GuestCommand {
            action: "setting the time zone and locale",
            detail: format!("{status:?}: {}", excerpt(&output.stderr_text())),
        }),
    }
}

/// Root script that changes only what differs; both values are validated and quoted.
#[cfg(windows)]
fn script(environment: &Environment) -> String {
    windows::script(environment)
}

#[cfg(not(windows))]
fn script(environment: &Environment) -> String {
    script_with_locale_setter(environment, r#"localectl set-locale "LANG=$locale""#)
}

fn script_with_locale_setter(environment: &Environment, setter: &str) -> String {
    format!(
        r#"set -eu
zone={zone}
locale={locale}
if [ ! -f "/usr/share/zoneinfo/$zone" ]; then
    echo "unknown time zone: $zone" >&2
    exit {UNKNOWN_TIMEZONE}
fi
if [ "$(timedatectl show --property=Timezone --value)" != "$zone" ]; then
    timedatectl set-timezone "$zone"
fi
if [ -f /etc/timezone ] && [ "$(cat /etc/timezone)" != "$zone" ]; then
    printf '%s\n' "$zone" > /etc/timezone
fi
if [ "$locale" != C.UTF-8 ] && ! locale -a | grep -qixF "${{locale%.UTF-8}}.utf8"; then
    if ! grep -qxF "$locale UTF-8" /usr/share/i18n/SUPPORTED; then
        echo "unsupported locale: $locale" >&2
        exit {UNSUPPORTED_LOCALE}
    fi
    grep -qxF "$locale UTF-8" /etc/locale.gen || printf '%s UTF-8\n' "$locale" >> /etc/locale.gen
    locale-gen >/dev/null
fi
if [ "$(sed -n 's/^LANG=//p' /etc/locale.conf 2>/dev/null | tr -d '"')" != "$locale" ]; then
    {setter}
fi
"#,
        zone = cm_guest::quote(&environment.timezone),
        locale = cm_guest::quote(&environment.locale),
    )
}

/// An IANA-style name such as `Asia/Taipei`, `UTC` or `Etc/GMT+8`.
fn is_timezone(name: &str) -> bool {
    !name.is_empty()
        && name.len() <= MAX_TIMEZONE_LEN
        && name.split('/').all(|part| {
            part.starts_with(|first: char| first.is_ascii_alphanumeric())
                && part
                    .bytes()
                    .all(|byte| byte.is_ascii_alphanumeric() || b"_+-".contains(&byte))
        })
}

/// `C.UTF-8`, or a language (2–3 lower-case letters) with an optional territory
/// (2 capitals or 3 digits), in UTF-8: what the daemon's settings allow.
fn is_locale(name: &str) -> bool {
    let Some(base) = name.strip_suffix(".UTF-8") else {
        return false;
    };
    if base == "C" {
        return true;
    }
    let (language, territory) = match base.split_once('_') {
        Some((language, territory)) => (language, Some(territory)),
        None => (base, None),
    };
    let is_language =
        (2..=3).contains(&language.len()) && language.bytes().all(|byte| byte.is_ascii_lowercase());
    let is_territory = territory.is_none_or(|territory| {
        (territory.len() == 2 && territory.bytes().all(|byte| byte.is_ascii_uppercase()))
            || (territory.len() == 3 && territory.bytes().all(|byte| byte.is_ascii_digit()))
    });
    is_language && is_territory
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn accepts_ordinary_settings() {
        for (timezone, locale) in [
            ("Asia/Taipei", "zh_TW.UTF-8"),
            ("UTC", "C.UTF-8"),
            ("America/Argentina/Buenos_Aires", "es_419.UTF-8"),
            ("Etc/GMT+8", "en_US.UTF-8"),
            ("Europe/Berlin", "de.UTF-8"),
        ] {
            assert!(
                Environment::new(timezone, locale).is_ok(),
                "{timezone} {locale}"
            );
        }
    }

    #[test]
    fn refuses_names_that_could_escape_or_inject() {
        for timezone in [
            "",
            "../../etc/shadow",
            "/etc/passwd",
            "Asia//Taipei",
            "Asia/Taipei/",
            "Asia/.hidden",
            "Asia/Taipei; reboot",
            "Asia/Taipei\nUTC",
            "Asia/$(id)",
            "-rf",
        ] {
            assert!(
                matches!(
                    Environment::new(timezone, "C.UTF-8"),
                    Err(InstanceError::InvalidTimezone(_))
                ),
                "{timezone:?}"
            );
        }
        assert!(Environment::new(&"A".repeat(65), "C.UTF-8").is_err());
        for locale in [
            "",
            "en_US",
            "en_US.utf8",
            "en_US.ISO-8859-1",
            "EN_us.UTF-8",
            "en_US.UTF-8; reboot",
            "en_US.UTF-8\n",
            "../x.UTF-8",
            "C",
        ] {
            assert!(
                matches!(
                    Environment::new("UTC", locale),
                    Err(InstanceError::InvalidLocale(_))
                ),
                "{locale:?}"
            );
        }
    }

    #[test]
    fn the_script_is_idempotent_and_keeps_the_locale_across_glibc_updates() {
        let environment = Environment::new("Asia/Taipei", "zh_TW.UTF-8").unwrap();
        let text = script(&environment);
        assert!(text.starts_with("set -eu\nzone='Asia/Taipei'\nlocale='zh_TW.UTF-8'\n"));
        // Each change only when it differs.
        assert!(text.contains(
            r#"if [ "$(timedatectl show --property=Timezone --value)" != "$zone" ]; then"#
        ));
        assert!(text.contains(r#"grep -qixF "${locale%.UTF-8}.utf8""#));
        assert!(text.contains("/etc/locale.gen || printf"));
        #[cfg(not(windows))]
        assert!(text.contains(r#"localectl set-locale "LANG=$locale""#));
        #[cfg(windows)]
        assert!(text.contains(r#"update-locale --locale-file /etc/locale.conf "LANG=$locale""#));
    }

    #[cfg(not(windows))]
    #[test]
    fn keeps_the_non_windows_script_unchanged() {
        use sha2::{Digest, Sha256};

        let environment = Environment::new("America/Los_Angeles", "en_US.UTF-8").unwrap();
        let digest: [u8; 32] = Sha256::digest(script(&environment)).into();
        assert_eq!(
            digest,
            [
                0xac, 0x6b, 0xf8, 0x6f, 0x9f, 0xbd, 0xdb, 0x9f, 0x96, 0x12, 0x80, 0x34, 0x1e, 0xcb,
                0xaa, 0xea, 0x43, 0xf3, 0x1e, 0x1e, 0xc4, 0x87, 0xbe, 0xf0, 0x63, 0x43, 0x12, 0x11,
                0xf4, 0x16, 0xef, 0x6b,
            ]
        );
    }

    #[test]
    #[allow(clippy::disallowed_methods)] // A syntax check; the test holds no descriptors.
    fn the_script_is_valid_shell() {
        let environment = Environment::new("Asia/Taipei", "zh_TW.UTF-8").unwrap();
        let status = std::process::Command::new("/bin/sh")
            .arg("-n")
            .arg("-c")
            .arg(script(&environment))
            .status()
            .unwrap();
        assert!(status.success());
    }
}
