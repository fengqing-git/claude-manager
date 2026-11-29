//! Calls on xdg-desktop-portal-gtk, which D-Bus starts when it is not running yet. No time
//! limit: a person may keep GTK's dialog open for as long as they like.

use zbus::Connection;
use zbus::zvariant::OwnedObjectPath;

use super::service::Call;
use super::{FILE_CHOOSER, GTK_NAME, PORTAL_PATH, REQUEST, Results};

pub(super) async fn call(
    connection: &Connection,
    method: &'static str,
    call: &Call,
) -> zbus::Result<(u32, Results)> {
    let reply = connection
        .call_method(
            Some(GTK_NAME),
            PORTAL_PATH,
            Some(FILE_CHOOSER),
            method,
            &(
                &call.handle,
                &call.app_id,
                &call.parent_window,
                &call.title,
                &call.options,
            ),
        )
        .await?;
    reply.body().deserialize::<(u32, Results)>()
}

pub(super) async fn close(connection: &Connection, handle: &OwnedObjectPath) -> zbus::Result<()> {
    connection
        .call_method(Some(GTK_NAME), handle, Some(REQUEST), "Close", &())
        .await?;
    Ok(())
}
