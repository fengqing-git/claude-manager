//! The macOS keychain's `<Browser> Safe Storage` items. Reading one makes macOS ask the user;
//! a browser whose item the user refused is not asked again while the daemon runs, until
//! [`forget_refusals`]. Never compiled into tests.

use std::collections::BTreeSet;
use std::sync::Mutex;

use zeroize::Zeroizing;

use super::chromium::Chromium;
use super::crypto::{MAC_ITERATIONS, cbc_key};
use super::unlock::{CookieKey, Unlock};

/// `userCanceled` and `errSecAuthFailed`: the user said no.
const REFUSALS: [i32; 2] = [-128, -25_293];

static REFUSED: Mutex<BTreeSet<&'static str>> = Mutex::new(BTreeSet::new());

pub(super) struct Keychain;

impl Unlock for Keychain {
    fn key(&self, browser: &Chromium) -> Option<CookieKey> {
        if REFUSED
            .lock()
            .map_or(true, |refused| refused.contains(browser.name))
        {
            return None;
        }
        let service = format!("{} Safe Storage", browser.name);
        match security_framework::passwords::get_generic_password(&service, browser.name) {
            Ok(password) => {
                let password = Zeroizing::new(password);
                Some(CookieKey::Cbc(cbc_key(&password, MAC_ITERATIONS)))
            }
            Err(error) => {
                tracing::debug!(
                    browser = browser.name,
                    code = error.code(),
                    "browser cookie key unavailable"
                );
                if REFUSALS.contains(&error.code())
                    && let Ok(mut refused) = REFUSED.lock()
                {
                    refused.insert(browser.name);
                }
                None
            }
        }
    }
}

pub(super) fn forget_refusals() {
    if let Ok(mut refused) = REFUSED.lock() {
        refused.clear();
    }
}
