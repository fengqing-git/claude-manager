//! The page of a sign-in that the app began in an account and shows itself. The official program
//! hands the same address to Linux's browser, before or after the app has read it.

use std::collections::HashMap;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

use ::url::Url;
use cm_model::InstanceId;

use super::GuestBrowser;

#[derive(Default)]
pub(super) struct Pages(Mutex<HashMap<InstanceId, Own>>);

enum Own {
    /// Nobody knows it yet. These may be it, or another program's that signs in with Google.
    Unknown(Vec<Url>),
    At(Url),
}

impl Pages {
    /// Whether `url`, which a program asked for, does not open, or not yet.
    pub(super) fn keeps(&self, instance: InstanceId, url: &Url) -> bool {
        match self.lock().get_mut(&instance) {
            Some(Own::At(own)) => own == url,
            Some(Own::Unknown(kept)) if crate::login::is_google_authorization(url) => {
                kept.push(url.clone());
                true
            }
            Some(Own::Unknown(_)) | None => false,
        }
    }

    fn begin(&self, instance: InstanceId) {
        self.lock().insert(instance, Own::Unknown(Vec::new()));
    }

    /// Those that were kept until now and are of others.
    fn is_at(&self, instance: InstanceId, own: &Url) -> Vec<Url> {
        let before = self.lock().insert(instance, Own::At(own.clone()));
        let mut others = kept(before);
        others.retain(|url| url != own);
        others
    }

    fn end(&self, instance: InstanceId) -> Vec<Url> {
        kept(self.lock().remove(&instance))
    }

    fn lock(&self) -> MutexGuard<'_, HashMap<InstanceId, Own>> {
        self.0.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

fn kept(own: Option<Own>) -> Vec<Url> {
    match own {
        Some(Own::Unknown(kept)) => kept,
        Some(Own::At(_)) | None => Vec::new(),
    }
}

/// One of them, until it is dropped.
pub(crate) struct Page {
    browser: Arc<GuestBrowser>,
    instance: InstanceId,
}

impl Page {
    pub(super) fn begin(browser: Arc<GuestBrowser>, instance: InstanceId) -> Self {
        browser.own.begin(instance);
        Self { browser, instance }
    }

    pub(crate) fn is_at(&self, url: &Url) {
        self.show(self.browser.own.is_at(self.instance, url));
    }

    /// The program failed before it had one, so what was asked for is of others.
    pub(crate) fn had_none(self) {
        self.show(self.browser.own.end(self.instance));
    }

    fn show(&self, others: Vec<Url>) {
        for url in others {
            self.browser.show_from_guest(self.instance, &url);
        }
    }
}

impl Drop for Page {
    fn drop(&mut self) {
        self.browser.own.end(self.instance);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn google(state: &str) -> Url {
        let page = "https://accounts.google.com/o/oauth2/auth?client_id=made-up&state=";
        Url::parse(&format!("{page}{state}")).unwrap()
    }

    #[test]
    fn only_the_page_of_the_apps_own_sign_in_is_one_while_that_goes_on() {
        let (own, other) = (google("one"), google("two"));
        let page = Url::parse("https://example.com/").unwrap();
        let (here, there) = (InstanceId::generate(), InstanceId::generate());
        let pages = Pages::default();
        assert!(!pages.keeps(here, &own));

        pages.begin(here);
        assert!(!pages.keeps(there, &own) && !pages.keeps(here, &page));
        assert!(pages.is_at(here, &own).is_empty());
        assert!(pages.keeps(here, &own));
        assert!(!pages.keeps(here, &other), "of one in a terminal");
        assert!(pages.end(here).is_empty());
        assert!(!pages.keeps(here, &own));
    }

    #[test]
    fn what_others_ask_for_before_it_is_known_is_not_lost() {
        let (own, other) = (google("one"), google("two"));
        let here = InstanceId::generate();
        let pages = Pages::default();
        pages.begin(here);
        assert!(pages.keeps(here, &other) && pages.keeps(here, &own));
        assert_eq!(pages.is_at(here, &own), std::slice::from_ref(&other));
        assert!(pages.end(here).is_empty());

        pages.begin(here);
        assert!(pages.keeps(here, &other));
        assert_eq!(pages.end(here), [other], "it never had one");
    }
}
