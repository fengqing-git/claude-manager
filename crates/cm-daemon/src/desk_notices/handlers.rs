//! `deskNotice.*`, asked for by this computer's own app alone (`crate::origin`).

use std::sync::Arc;

use cm_model::Preferences;
use cm_proto::chat::MAX_WINDOW_CHARS;
use cm_proto::{
    ApiError, DeskNoticePlace, DeskNotices, DismissDeskNotices, MAX_DESK_NOTICE_ID_BYTES,
    MAX_DESK_NOTICE_IDS, MAX_DESK_SIGHT_CHATS, SetDeskQuiet, SetDeskSight,
};
use jiff::Timestamp;
use jiff::tz::TimeZone;

use super::quiet;
use crate::connection::ConnectionId;
use crate::daemon::Daemon;
use crate::handlers::preferences::record_quiet;

pub(crate) fn list(daemon: &Daemon) -> DeskNotices {
    daemon.notice_window.list()
}

pub(crate) async fn dismiss(
    daemon: &Arc<Daemon>,
    params: DismissDeskNotices,
) -> Result<(), ApiError> {
    let is_too_long = |id: &String| id.len() > MAX_DESK_NOTICE_ID_BYTES;
    if params.ids.len() > MAX_DESK_NOTICE_IDS || params.ids.iter().any(is_too_long) {
        return Err(ApiError::invalid_request("too many ids, or one too long"));
    }
    let ended = daemon.notice_window.dismiss(&params.ids);
    if !params.is_seen {
        return Ok(());
    }
    for place in ended {
        let chat = match place {
            DeskNoticePlace::Chat { chat } => Some(chat),
            DeskNoticePlace::Goal { goal, .. } => {
                daemon.crew.goal_view(&goal).ok().and_then(|goal| goal.chat)
            }
            _ => None,
        };
        let Some(chat) = chat else { continue };
        if let Err(error) = daemon.chat.seen(&chat).await {
            tracing::debug!(code = %error.code, "a conversation read on its card is not live any more");
        }
    }
    Ok(())
}

pub(crate) async fn set_quiet(
    daemon: &Daemon,
    params: SetDeskQuiet,
) -> Result<Preferences, ApiError> {
    let until = params
        .until
        .map(|until| quiet::ends(until, Timestamp::now(), &TimeZone::system()));
    record_quiet(daemon, until, None).await
}

pub(crate) fn set_sight(
    daemon: &Daemon,
    connection: ConnectionId,
    params: SetDeskSight,
) -> Result<(), ApiError> {
    let is_window = (1..=MAX_WINDOW_CHARS).contains(&params.window.chars().count());
    if !is_window || params.chats.len() > MAX_DESK_SIGHT_CHATS {
        return Err(ApiError::invalid_request(
            "a window's name is missing or too long, or it shows too many conversations",
        ));
    }
    daemon.notice_window.see(connection, params);
    Ok(())
}
