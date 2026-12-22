//! Bringing the main window up on what a notice is about. The place waits here until the main
//! window's page takes it, so it is found also by a page that is only just loading, as when a
//! click on a notification of an earlier version opened the app.

use std::sync::{Mutex, PoisonError};

use cm_proto::DeskNoticePlace;
use serde::{Deserialize, Serialize};
use tauri::{AppHandle, Emitter, Manager, Runtime};

use crate::{lifecycle, window};

/// Tells the main window's page that a place waits (`notice_open_take`). It has no payload.
const OPEN_EVENT: &str = "cm://notice-open";

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(untagged)]
pub(crate) enum Place {
    Settings(SettingsPlace),
    Notice(DeskNoticePlace),
}

/// What the notice window opens beside the notices' own places.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "camelCase")]
pub(crate) enum SettingsPlace {
    NotificationSettings,
}

impl From<DeskNoticePlace> for Place {
    fn from(place: DeskNoticePlace) -> Self {
        Self::Notice(place)
    }
}

/// Where the main window is to go, until its page takes it.
#[derive(Debug, Default)]
pub(crate) struct Opening(Mutex<Option<Place>>);

impl Opening {
    fn put(&self, place: Place) {
        *self.0.lock().unwrap_or_else(PoisonError::into_inner) = Some(place);
    }

    pub(super) fn take(&self) -> Option<Place> {
        self.0.lock().unwrap_or_else(PoisonError::into_inner).take()
    }
}

/// Brings the main window up, on `place`. Any thread.
pub(crate) fn open<R: Runtime>(app: &AppHandle<R>, place: impl Into<Place>) {
    if let Some(opening) = app.try_state::<Opening>() {
        opening.put(place.into());
    }
    lifecycle::reveal_when_painted(app);
    if let Err(error) = app.emit_to(window::MAIN, OPEN_EVENT, ()) {
        tracing::warn!(%error, "could not tell the window what to open");
    }
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    #[test]
    fn a_place_is_a_notices_or_the_notifications_settings() {
        for (value, place) in [
            (
                json!({"kind": "notificationSettings"}),
                Place::Settings(SettingsPlace::NotificationSettings),
            ),
            (json!({"kind": "app"}), DeskNoticePlace::App.into()),
            (
                json!({"kind": "goal", "project": "p1", "goal": "g1", "task": "t1"}),
                DeskNoticePlace::Goal {
                    project: "p1".into(),
                    goal: "g1".into(),
                    task: Some("t1".into()),
                }
                .into(),
            ),
        ] {
            assert_eq!(serde_json::to_value(&place).unwrap(), value);
            assert_eq!(serde_json::from_value::<Place>(value).unwrap(), place);
        }
        for other in [json!({"kind": "terminal"}), json!({}), json!("app")] {
            assert!(
                serde_json::from_value::<Place>(other.clone()).is_err(),
                "{other}"
            );
        }
    }

    #[test]
    fn the_main_window_takes_a_place_once_and_only_the_last() {
        let opening = Opening::default();
        assert_eq!(opening.take(), None);
        opening.put(DeskNoticePlace::App.into());
        opening.put(DeskNoticePlace::Lineup.into());
        assert_eq!(opening.take(), Some(DeskNoticePlace::Lineup.into()));
        assert_eq!(opening.take(), None);
    }
}
