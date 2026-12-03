//! The account's name, colour and picture, and whether its icon shows them, from the daemon.

use base64::Engine;
use base64::engine::general_purpose::STANDARD;
use cm_model::InstanceId;
use cm_proto::InstanceTarget;
use cm_proto::method::{InstanceAvatarGet, InstanceGet, PrefsGet};

use crate::desktop::icon::AccountLook;
use crate::link::DaemonLink;

/// An avatar is a 512-pixel PNG; anything far larger is not one.
const MAX_PICTURE_BYTES: usize = 8 << 20;

/// `None` while the daemon cannot say.
pub(super) async fn fetch_look(link: &DaemonLink, instance: InstanceId) -> Option<AccountLook> {
    let target = InstanceTarget {
        instance: instance.to_string(),
    };
    let view = link.call_typed::<InstanceGet>(target.clone()).await.ok()?;
    let has_badge = link
        .call_typed::<PrefsGet>(())
        .await
        .ok()?
        .shows_desktop_icon_avatar(instance);
    let picture = match view.instance.avatar {
        Some(_) if has_badge => link
            .call_typed::<InstanceAvatarGet>(target)
            .await
            .ok()
            .flatten()
            .and_then(|avatar| picture_bytes(&avatar.data_url)),
        _ => None,
    };
    Some(AccountLook {
        name: view.instance.name.to_string(),
        color: view.instance.color,
        picture,
        has_badge,
    })
}

/// The bytes of a `data:image/…;base64,` URL; a picture that cannot be read leaves the badge
/// with the account's initial.
fn picture_bytes(data_url: &str) -> Option<Vec<u8>> {
    let (header, encoded) = data_url.split_once(',')?;
    if !header.starts_with("data:image/") || !header.ends_with(";base64") {
        return None;
    }
    if encoded.len() > MAX_PICTURE_BYTES / 3 * 4 + 4 {
        return None;
    }
    STANDARD.decode(encoded).ok()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_a_picture_from_its_data_url_only() {
        assert_eq!(
            picture_bytes("data:image/png;base64,aGVsbG8="),
            Some(b"hello".to_vec())
        );
        assert_eq!(picture_bytes("data:text/html;base64,aGVsbG8="), None);
        assert_eq!(picture_bytes("data:image/png,hello"), None);
        assert_eq!(picture_bytes("data:image/png;base64,***"), None);
        let huge = format!(
            "data:image/png;base64,{}",
            "A".repeat(MAX_PICTURE_BYTES * 2)
        );
        assert_eq!(picture_bytes(&huge), None);
    }
}
