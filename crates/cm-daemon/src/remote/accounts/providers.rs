//! An account's agents that have no fields of their own, as the phones read them: how each
//! stands and whose sign-in it is, masked. Its own words, and where a key goes, stay here.

use cm_proto::provider::wire;
use cm_proto::{ProviderProblem, ProviderQuota, ProviderSetup, ProviderSignIn, ProviderStatus};
use cm_remote::api::{
    AccountIdentity, AccountProvider, ProviderStanding, ProviderSummary, mask_email,
};
use jiff::Timestamp;

use super::provider_quota::quota_of;

fn standing_of(status: &ProviderStatus) -> ProviderStanding {
    match status.setup {
        ProviderSetup::Waiting | ProviderSetup::Installing { .. } => {
            return ProviderStanding::SettingUp;
        }
        ProviderSetup::Failed { .. } => return ProviderStanding::Failed,
        ProviderSetup::Unknown => return ProviderStanding::Unknown,
        ProviderSetup::Ready => {}
    }
    match status.problem {
        Some(ProviderProblem::Suspended { .. }) => return ProviderStanding::Suspended,
        Some(ProviderProblem::KeyRefused { .. }) => return ProviderStanding::KeyRefused,
        Some(ProviderProblem::SettingsBroken { .. }) => return ProviderStanding::Failed,
        Some(ProviderProblem::Unknown) | None => {}
    }
    match status.sign_in {
        ProviderSignIn::Unread => ProviderStanding::Unread,
        ProviderSignIn::SignedOut | ProviderSignIn::LeftBehind => ProviderStanding::SignedOut,
        ProviderSignIn::ApiKey { .. } | ProviderSignIn::Account { .. } => ProviderStanding::Ready,
        ProviderSignIn::Ended { .. } => ProviderStanding::SignInEnded,
        ProviderSignIn::Unknown => ProviderStanding::Unknown,
    }
}

pub(crate) fn account_providers(all: &[ProviderStatus]) -> Vec<AccountProvider> {
    all.iter()
        .map(|status| AccountProvider {
            provider: wire(status.provider),
            standing: standing_of(status),
        })
        .collect()
}

/// `quota` is what it used, as last read.
pub(super) fn summary_of_provider(
    status: &ProviderStatus,
    quota: Option<&ProviderQuota>,
    now: Timestamp,
) -> ProviderSummary {
    let (email, plan, is_key) = match &status.sign_in {
        ProviderSignIn::Account { email, plan } => (email.as_deref(), plan.as_deref(), false),
        ProviderSignIn::Ended { email } => (email.as_deref(), None, false),
        ProviderSignIn::ApiKey { .. } => (None, None, true),
        ProviderSignIn::Unread
        | ProviderSignIn::SignedOut
        | ProviderSignIn::LeftBehind
        | ProviderSignIn::Unknown => (None, None, false),
    };
    ProviderSummary {
        provider: wire(status.provider),
        standing: standing_of(status),
        identity: email.map(|email| AccountIdentity {
            masked: mask_email(email),
        }),
        plan: plan.map(|plan| cm_remote::fit_text(plan, cm_remote::MAX_NAME_LEN)),
        is_key,
        quota: quota
            .filter(|_| !is_key)
            .map(|quota| quota_of(quota, now))
            .unwrap_or_default(),
    }
}

#[cfg(test)]
mod tests {
    use cm_model::Provider;
    use cm_proto::{ApiError, ErrorCode};
    use jiff::Timestamp;

    use super::*;

    fn ready(sign_in: ProviderSignIn, problem: Option<ProviderProblem>) -> ProviderStatus {
        ProviderStatus {
            setup: ProviderSetup::Ready,
            sign_in,
            problem,
            ..ProviderStatus::unread(Provider::Antigravity)
        }
    }

    fn signed_in() -> ProviderSignIn {
        ProviderSignIn::Account {
            email: Some("somebody@example.com".to_owned()),
            plan: Some("Google AI Pro".to_owned()),
        }
    }

    #[test]
    fn what_stands_in_the_way_goes_before_who_is_signed_in() {
        let at = Timestamp::UNIX_EPOCH;
        let words = || "words".to_owned();
        let suspended = ProviderProblem::Suspended {
            words: words(),
            appeal_page: None,
            at,
        };
        let refused = ProviderProblem::KeyRefused { words: words(), at };
        let broken = ProviderProblem::SettingsBroken {
            file: "settings.json".to_owned(),
            words: None,
        };
        for (problem, standing) in [
            (None, ProviderStanding::Ready),
            (Some(suspended), ProviderStanding::Suspended),
            (Some(refused), ProviderStanding::KeyRefused),
            (Some(broken), ProviderStanding::Failed),
        ] {
            assert_eq!(standing_of(&ready(signed_in(), problem)), standing);
        }
        for (sign_in, standing) in [
            (ProviderSignIn::Unread, ProviderStanding::Unread),
            (ProviderSignIn::LeftBehind, ProviderStanding::SignedOut),
            (
                ProviderSignIn::Ended { email: None },
                ProviderStanding::SignInEnded,
            ),
        ] {
            assert_eq!(standing_of(&ready(sign_in, None)), standing);
        }
        let failed = ProviderStatus {
            setup: ProviderSetup::Failed {
                error: ApiError::new(ErrorCode::ProviderNotInstalled, "no room"),
            },
            ..ready(signed_in(), None)
        };
        assert_eq!(standing_of(&failed), ProviderStanding::Failed);
        let new = ProviderStatus::unread(Provider::Antigravity);
        assert_eq!(standing_of(&new), ProviderStanding::SettingUp);
    }

    #[test]
    fn a_phone_reads_no_whole_address_and_not_where_a_key_goes() {
        let told = summary_of_provider(&ready(signed_in(), None), None, Timestamp::UNIX_EPOCH);
        let masked = told.identity.unwrap().masked;
        assert!(!masked.contains("somebody"), "{masked}");
        assert_eq!(told.plan.as_deref(), Some("Google AI Pro"));
        assert!(!told.is_key);

        let host = Some("keys.example.com".to_owned());
        let key = summary_of_provider(
            &ready(ProviderSignIn::ApiKey { host }, None),
            None,
            Timestamp::UNIX_EPOCH,
        );
        assert!(key.is_key && key.identity.is_none() && key.plan.is_none());
        let written = serde_json::to_string(&key).unwrap();
        assert!(!written.contains("keys.example.com"), "{written}");
    }
}
