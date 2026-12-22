//! What a change of an account says about following its proxy's time zone and language.

use cm_model::{Instance, Timezone};
use cm_proto::{ApiError, ErrorCode, InstancePatch};
use cm_store::{Region, RegionFollow};

use crate::errors::api;
use crate::region::is_in_linux;

/// A time zone somebody chose. It keeps the name it was chosen by, as the app's list has old
/// ones on some computers; Linux is given today's (`region::todays_name`).
pub(super) fn chosen_timezone(name: &str) -> Result<Timezone, ApiError> {
    let timezone = Timezone::parse(name).map_err(api)?;
    if is_in_linux(&timezone) {
        return Ok(timezone);
    }
    Err(
        ApiError::new(ErrorCode::InvalidTimezone, "Linux has no such time zone")
            .with_param("timezone", timezone),
    )
}

/// What the person, or the app for them, said with a change.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum RegionChoice {
    Nothing,
    /// Both go by the proxy.
    Follow,
    /// Neither does.
    Own(Named),
}

/// What a change says the time zone and the language are instead of the proxy's.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Named {
    Nothing,
    Language,
    /// With or without a language.
    Timezone,
}

impl RegionChoice {
    pub(super) fn of(patch: &InstancePatch) -> Self {
        let named = match (&patch.timezone, &patch.locale) {
            (Some(_), _) => Named::Timezone,
            (None, Some(_)) => Named::Language,
            (None, None) => Named::Nothing,
        };
        match patch.follow_proxy_region {
            Some(true) => Self::Follow,
            Some(false) => Self::Own(named),
            None if named == Named::Nothing => Self::Nothing,
            // Choosing either is choosing not to follow.
            None => Self::Own(named),
        }
    }

    pub(super) fn is_following(self) -> bool {
        self == Self::Follow
    }

    /// Refuses to leave an account with a time zone that nobody chose and no proxy confirmed,
    /// such as the one a new account has until its proxy is asked: it would start with it.
    pub(super) fn check(self, region: &Region, current: &Instance) -> Result<(), ApiError> {
        let is_missing = !current.is_timezone_settled
            && match self {
                Self::Nothing | Self::Follow | Self::Own(Named::Timezone) => false,
                // Of an account from before the daemon kept it, the app knows that it was chosen.
                Self::Own(Named::Nothing) => region.follow == RegionFollow::Both,
                Self::Own(Named::Language) => {
                    region.follow == RegionFollow::Both
                        || current.environment.timezone == Timezone::utc()
                }
            };
        if is_missing {
            return Err(ApiError::invalid_request(
                "an account that stops following its proxy needs a timezone",
            ));
        }
        Ok(())
    }

    /// The account's `region` after the change that makes `current` `updated`. An owner who says
    /// that the time zone was chosen, after it was assumed not to be, gets it back.
    pub(super) fn applied(
        self,
        region: &Region,
        current: &Instance,
        updated: &mut Instance,
    ) -> Region {
        match self {
            Self::Nothing => region.clone(),
            Self::Own(named) => {
                if let Some(before) = region.before.clone().filter(|_| named == Named::Nothing) {
                    updated.environment.timezone = before;
                }
                Region {
                    follow: RegionFollow::Own,
                    ..Region::default()
                }
            }
            Self::Follow => Region {
                follow: RegionFollow::Both,
                // Only the time zone it confirmed is confirmed.
                confirmed_by: region
                    .confirmed_by
                    .filter(|_| updated.environment.timezone == current.environment.timezone),
                before: None,
            },
        }
    }
}

#[cfg(test)]
#[path = "region_choice_tests.rs"]
mod tests;
