//! What the phones' side keeps across starts of the daemon: what keyed requests came to, an hour
//! (`remote::api::crew::again`), and what phones were told and are yet to be rung for
//! (`remote::push::crew_told`).

use cm_proto::ApiError;
use jiff::{SignedDuration, Timestamp};

use super::Crew;

const KEPT_FOR: SignedDuration = SignedDuration::from_hours(1);

impl Crew {
    pub(crate) async fn keep_answer(&self, key: &str, answer: String) -> Result<(), ApiError> {
        let (key, now) = (key.to_owned(), Timestamp::now());
        self.store
            .call(move |store| store.keep_crew_answer(&key, &answer, now, now - KEPT_FOR))
            .await
    }

    pub(crate) async fn kept_answer(&self, key: &str) -> Result<Option<String>, ApiError> {
        let key = key.to_owned();
        self.store
            .call(move |store| store.crew_answer(&key, Timestamp::now() - KEPT_FOR))
            .await
    }

    pub(crate) async fn keep_phones_told(&self, told: String) -> Result<(), ApiError> {
        self.store
            .call(move |store| store.keep_crew_told(&told))
            .await
    }

    pub(crate) async fn phones_told(&self) -> Result<Option<String>, ApiError> {
        self.store.call(|store| store.crew_told()).await
    }
}
