//! What leaves the person's own screens of an account's agent: plugins and problem reports learn
//! whether somebody is signed in, and nothing that is that person's.

use cm_proto::{ErrorCode, ProviderProblem, ProviderSetup, ProviderSignIn, ProviderStatus};

/// Takes out who is signed in and on which plan, where a key goes, a sign-in under way, and the
/// provider's own words and pages, which can name the person or quote their settings.
pub(crate) fn make_nameless(status: &mut ProviderStatus) {
    status.signing_in = None;
    match &mut status.sign_in {
        ProviderSignIn::ApiKey { host } => *host = None,
        ProviderSignIn::Account { email, plan } => (*email, *plan) = (None, None),
        ProviderSignIn::Ended { email } => *email = None,
        ProviderSignIn::Unread
        | ProviderSignIn::SignedOut
        | ProviderSignIn::LeftBehind
        | ProviderSignIn::Unknown => {}
    }
    match &mut status.problem {
        Some(ProviderProblem::Suspended {
            words, appeal_page, ..
        }) => {
            words.clear();
            *appeal_page = None;
        }
        Some(ProviderProblem::KeyRefused { words, .. }) => words.clear(),
        Some(ProviderProblem::SettingsBroken { file, words }) => {
            // Whole, it can name the person's folders.
            let name = file.rsplit('/').next().unwrap_or_default();
            *file = name.to_owned();
            *words = None;
        }
        Some(ProviderProblem::Unknown) | None => {}
    }
    // Why it could not be installed is in our own scripts' words.
    if let ProviderSetup::Failed { error } = &mut status.setup
        && error.code != ErrorCode::ProviderNotInstalled
    {
        error
            .params
            .retain(|name, _| matches!(name.as_str(), "account" | "provider"));
    }
}

#[cfg(test)]
mod tests {
    use cm_model::Provider;
    use cm_proto::{ApiError, ProviderSignInKind, ProviderSignInStep, ProviderSigningIn};
    use jiff::Timestamp;

    use super::*;

    const AT: Timestamp = Timestamp::UNIX_EPOCH;

    fn secret() -> String {
        "SECRET@example.com".to_owned()
    }

    fn failed(code: ErrorCode) -> ProviderSetup {
        let error = ApiError::new(code, "it does not start")
            .with_param("account", "Work")
            .with_param("provider", "Antigravity")
            .with_param("detail", "no room");
        ProviderSetup::Failed { error }
    }

    #[test]
    fn only_that_somebody_is_signed_in_is_left() {
        let unread = || ProviderStatus::unread(Provider::Antigravity);
        let sign_ins = [
            (
                ProviderSignIn::ApiKey {
                    host: Some(secret()),
                },
                ProviderSignIn::ApiKey { host: None },
            ),
            (
                ProviderSignIn::Account {
                    email: Some(secret()),
                    plan: Some(secret()),
                },
                ProviderSignIn::Account {
                    email: None,
                    plan: None,
                },
            ),
            (
                ProviderSignIn::Ended {
                    email: Some(secret()),
                },
                ProviderSignIn::Ended { email: None },
            ),
            (ProviderSignIn::SignedOut, ProviderSignIn::SignedOut),
        ];
        let problems = [
            ProviderProblem::Suspended {
                words: secret(),
                appeal_page: Some(secret()),
                at: AT,
            },
            ProviderProblem::KeyRefused {
                words: secret(),
                at: AT,
            },
            ProviderProblem::SettingsBroken {
                file: format!("/home/{}/.gemini/settings.json", secret()),
                words: Some(secret()),
            },
        ];
        for (sign_in, left) in sign_ins {
            for problem in problems.clone() {
                let mut status = ProviderStatus {
                    version: Some("1.6.6".to_owned()),
                    setup: failed(ErrorCode::ProviderFailed),
                    sign_in: sign_in.clone(),
                    signing_in: Some(ProviderSigningIn {
                        way: ProviderSignInKind::Code,
                        step: ProviderSignInStep::Failed {
                            error: ApiError::internal(secret()),
                        },
                        started_at: AT,
                    }),
                    problem: Some(problem),
                    ..unread()
                };
                let before = serde_json::to_string(&status).unwrap();
                assert!(before.contains("SECRET"), "{before}");
                make_nameless(&mut status);
                assert_eq!(status.sign_in, left);
                assert!(status.problem.is_some(), "that there is one stays");
                let text = serde_json::to_string(&status).unwrap();
                assert!(!text.contains("SECRET"), "{text}");
                assert!(!text.contains("no room"), "{text}");
                for kept in ["1.6.6", "provider_failed", "Work"] {
                    assert!(text.contains(kept), "{text}");
                }
            }
        }
    }

    #[test]
    fn why_it_could_not_be_installed_stays() {
        let setup = failed(ErrorCode::ProviderNotInstalled);
        let mut status = ProviderStatus {
            setup: setup.clone(),
            ..ProviderStatus::unread(Provider::Antigravity)
        };
        make_nameless(&mut status);
        assert_eq!(status.setup, setup);
    }
}
