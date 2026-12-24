//! What an account that follows its proxy gets from where that exits: the rules of
//! `environmentForProxy` in the app (`proxyRegion.ts`), but stricter. When nothing says where
//! the proxy exits nothing is decided, a time zone that names no place says nothing, and old
//! names become the ones Linux has.

use std::fmt;

use cm_model::{Locale, ProxyLocationOverride, Timezone};

use super::countries::Country;
use super::zone_names::{is_place, todays_name};
use crate::proxy_check::Checked;

/// Where a proxy exits, as far as anything says. `Debug` never shows it.
#[derive(Clone, PartialEq, Eq)]
pub(crate) struct Exit {
    /// As clients see it: for a hidden proxy, what stands for the address.
    pub(crate) ip: String,
    /// The address other sites see, when Claude sees another one of the same way out.
    pub(crate) others_ip: Option<String>,
    /// ISO 3166-1 alpha-2, or `XK`.
    pub(crate) country: Option<String>,
    pub(crate) timezone: Option<String>,
    /// Only what other sites see: Claude may see another exit, and has not said so yet.
    pub(crate) awaits_claude: bool,
}

impl fmt::Debug for Exit {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.debug_struct("Exit").finish_non_exhaustive()
    }
}

impl Exit {
    pub(crate) fn of(found: &Checked) -> Self {
        let check = &found.check;
        let location = check.location.as_ref();
        let located = location.and_then(|location| location.country_code.as_deref());
        Self {
            ip: check.exit_ip.clone(),
            others_ip: check.others_ip.clone(),
            // A code that is no country's must not hide what the address service said.
            country: [located, check.country.as_deref()]
                .into_iter()
                .flatten()
                .find(|code| Country::find(code).is_some())
                .map(str::to_owned),
            timezone: location.and_then(|location| location.timezone.clone()),
            awaits_claude: found.awaits_claude,
        }
    }

    /// Whether `ip` is an address of this exit.
    pub(super) fn is_at(&self, ip: &str) -> bool {
        self.ip == ip || self.others_ip.as_deref() == Some(ip)
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Decision {
    pub(crate) timezone: Timezone,
    /// `None`: the country has none of its own here, and the account keeps what it has.
    pub(crate) locale: Option<Locale>,
    /// The country's own, for a Linux that does not know `timezone`; `None` when there is no
    /// other.
    pub(crate) instead: Option<Timezone>,
    /// Only the country is known, and people there have several time zones, so it is worth
    /// asking again soon.
    pub(crate) is_guess: bool,
}

/// `None` when nothing says where the proxy exits. `correction` is what the person said of one
/// exit address, and counts for that one alone; `current` is the time zone the account has.
pub(crate) fn decide(
    exit: &Exit,
    correction: Option<&ProxyLocationOverride>,
    current: &Timezone,
) -> Option<Decision> {
    let correction = correction.filter(|correction| exit.is_at(&correction.exit_ip));
    let country = correction
        .and_then(|correction| correction.country_code.as_deref())
        .or(exit.country.as_deref())
        .and_then(Country::find);
    let named = match correction.and_then(|correction| correction.timezone.as_deref()) {
        Some(corrected) => known(corrected),
        // By the name it came with: `CET` is no place, though today's name for it is.
        None => exit
            .timezone
            .as_deref()
            .map(str::trim)
            .filter(|name| is_place(name))
            .and_then(known),
    };
    let usual = country.and_then(Country::usual_zone).and_then(known);
    let (timezone, is_guess) = match (named, country) {
        (Some(named), _) => (named, false),
        (None, Some(country)) => {
            let kept = known(current.as_str()).filter(|zone| country.has(zone.as_str()));
            (kept.or_else(|| usual.clone())?, country.is_spread())
        }
        (None, None) => return None,
    };
    Some(Decision {
        locale: country
            .and_then(Country::locale)
            .and_then(|locale| Locale::parse(locale).ok()),
        instead: usual.filter(|usual| *usual != timezone),
        timezone,
        is_guess,
    })
}

/// A real time zone, by the name Linux has for it.
fn known(name: &str) -> Option<Timezone> {
    Timezone::parse(todays_name(name.trim())).ok()
}

#[cfg(test)]
#[path = "decide_tests.rs"]
mod tests;
