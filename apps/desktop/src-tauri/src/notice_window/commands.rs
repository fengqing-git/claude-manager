//! The commands of the notice window's page, and the one by which the main window learns what a
//! notice opened. The page reaches nothing else of the app; what it may ask of the daemon is for
//! `gate` to say.

use std::time::Instant;

use cm_proto::ApiError;
use cm_proto::method::Call;
use serde::Deserialize;
use serde_json::Value;
use tauri::ipc::{Channel, InvokeResponseBody};
use tauri::{AppHandle, State, Webview};

use super::opening::Place;
use super::{NoticeWindow, Opening, hand_keyboard, is_notice, opening};
use crate::commands::daemon::check_main;
use crate::link::DaemonLink;
use crate::on_top::geometry::Rect;
use crate::operated::Operated;

/// More than the page ever draws.
const MAX_CARDS: usize = 200;

/// Something the page draws, in its own pixels from its top left corner.
#[derive(Debug, Clone, Copy, Deserialize)]
pub(crate) struct Card {
    x: f64,
    y: f64,
    width: f64,
    height: f64,
}

impl Card {
    /// What is worth keeping clicks for.
    fn rect(self) -> Option<Rect> {
        let Self {
            x,
            y,
            width,
            height,
        } = self;
        let is_drawn = [x, y, width, height].iter().all(|side| side.is_finite())
            && width > 0.0
            && height > 0.0;
        is_drawn.then_some(Rect {
            x,
            y,
            width,
            height,
        })
    }
}

/// Starts (or after a reload, restarts) the page's feed, with everything there is.
#[tauri::command]
pub(crate) fn notice_window_feed(
    webview: Webview,
    notices: State<'_, NoticeWindow>,
    channel: Channel<InvokeResponseBody>,
) -> Result<(), ApiError> {
    check(&webview)?;
    notices.stir(|desk| desk.attach(channel));
    Ok(())
}

/// What the page draws now. The window shows once that is something, and only there takes clicks.
#[tauri::command]
pub(crate) fn notice_window_layout(
    webview: Webview,
    notices: State<'_, NoticeWindow>,
    cards: Vec<Card>,
) -> Result<(), ApiError> {
    check(&webview)?;
    let cards = cards
        .into_iter()
        .filter_map(Card::rect)
        .take(MAX_CARDS)
        .collect();
    notices.stir(|desk| desk.drawn(cards));
    Ok(())
}

/// The person went into a field, or is done writing.
#[tauri::command]
pub(crate) fn notice_window_keyboard(
    app: AppHandle,
    webview: Webview,
    wanted: bool,
) -> Result<(), ApiError> {
    check(&webview)?;
    hand_keyboard(&app, wanted);
    Ok(())
}

/// Brings the main window up, on what a card is about.
#[tauri::command]
pub(crate) fn notice_window_open(
    app: AppHandle,
    webview: Webview,
    place: Place,
) -> Result<(), ApiError> {
    check(&webview)?;
    opening::open(&app, place);
    Ok(())
}

/// Passes a request on to the daemon, when it is one that a card here is for.
#[tauri::command]
pub(crate) async fn notice_window_call(
    webview: Webview,
    notices: State<'_, NoticeWindow>,
    operated: State<'_, Operated>,
    link: State<'_, DaemonLink>,
    method: String,
    params: Value,
) -> Result<Value, ApiError> {
    check(&webview)?;
    let call = Call::decode(&method, params.clone())
        .map_err(|error| ApiError::invalid_request(error.to_string()))?;
    let is_operated = operated.operator().is_some();
    if let Err(refusal) = notices.desk().check(&call, is_operated, Instant::now()) {
        tracing::info!(method, ?refusal, "refused what the notice window asked");
        return Err(refusal.into());
    }
    link.call(&method, params).await
}

/// Where a notice wants the main window, once.
#[tauri::command]
pub(crate) fn notice_open_take(
    webview: Webview,
    opening: State<'_, Opening>,
) -> Result<Option<Place>, ApiError> {
    check_main(&webview)?;
    Ok(opening.take())
}

/// Capabilities already keep other windows out; this refuses them again if one slips past.
fn check(webview: &Webview) -> Result<(), ApiError> {
    if is_notice(webview.label()) {
        Ok(())
    } else {
        Err(ApiError::invalid_request("this window shows no notices"))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_what_is_drawn_takes_clicks() {
        let card = |x: f64, width: f64, height: f64| Card {
            x,
            y: 10.0,
            width,
            height,
        };
        let drawn = card(28.0, 360.0, 120.0).rect().unwrap();
        assert_eq!((drawn.x, drawn.width), (28.0, 360.0));
        for nothing in [
            card(28.0, 0.0, 120.0),
            card(28.0, 360.0, -1.0),
            card(f64::NAN, 360.0, 120.0),
            card(28.0, f64::INFINITY, 120.0),
        ] {
            assert_eq!(nothing.rect(), None, "{nothing:?}");
        }
    }
}
