//! `chat.addFile`: a file for a message, whole or in parts, written into a running account for
//! the app alone.

use base64::Engine;
use base64::engine::general_purpose::STANDARD;
use cm_daemon::testing::{attachments, set_free_space};
use cm_proto::{AddChatFile, ErrorCode, StartInstance, method};

use crate::support::Chats;

/// Larger than one frame holds, so that it has to come in parts.
const LARGE: usize = 13 * 1024 * 1024;
const PART: usize = 4 * 1024 * 1024;

fn add(chats: &Chats, name: &str, data: &[u8]) -> AddChatFile {
    AddChatFile {
        instance: chats.chat_instance(),
        name: name.into(),
        data: STANDARD.encode(data),
        upload: None,
        offset: None,
        total: None,
    }
}

async fn start_account(chats: &Chats) {
    chats
        .cli
        .call::<method::InstanceStart>(StartInstance {
            instance: chats.instance.to_string(),
            wait: true,
        })
        .await
        .unwrap();
}

#[tokio::test]
async fn a_file_is_refused_without_half_a_gibibyte_to_spare() {
    let chats = Chats::start().await;
    start_account(&chats).await;
    let data = chats.daemon.paths.data_dir();
    let needed = 512 * 1024 * 1024 + 5;

    for free in [0, needed - 1] {
        set_free_space(data, chats.instance, free).unwrap();
        let full = chats
            .app
            .call::<method::ChatAddFile>(add(&chats, "a.txt", b"hello"))
            .await
            .unwrap_err();
        assert_eq!(full.code, ErrorCode::NotEnoughDisk);
        assert_eq!(full.param("available"), Some(free.to_string().as_str()));
        assert_eq!(full.param("needed"), Some("536870917"));
        assert!(full.param("account").is_some());
    }
    assert_eq!(attachments(data, chats.instance), Some(Vec::new()));

    set_free_space(data, chats.instance, needed).unwrap();
    let added = chats
        .app
        .call::<method::ChatAddFile>(add(&chats, "a.txt", b"hello"))
        .await
        .unwrap();
    let held = attachments(data, chats.instance).unwrap();
    assert_eq!(held, [(added.path.unwrap(), b"hello".to_vec())]);
    chats.stop().await;
}

#[tokio::test]
async fn a_file_reaches_a_running_account_from_the_app_alone() {
    let chats = Chats::start().await;
    let request = add(&chats, "財務報告 2026.xlsx", b"PK\x03\x04sheet");

    // The account must run, and is not started for a file.
    let stopped = chats
        .app
        .call::<method::ChatAddFile>(request.clone())
        .await
        .unwrap_err();
    assert_eq!(stopped.code, ErrorCode::InstanceNotRunning);
    assert!(stopped.param("account").is_some());
    start_account(&chats).await;

    let refused = chats
        .cli
        .call::<method::ChatAddFile>(request.clone())
        .await
        .unwrap_err();
    assert_eq!(refused.code, ErrorCode::InvalidRequest, "the app alone");

    let added = chats
        .app
        .call::<method::ChatAddFile>(request)
        .await
        .unwrap();
    assert_eq!(added.next, None);
    let path = added.path.unwrap();
    assert_eq!(
        path,
        format!(
            "/home/claude/.cache/cm/attachments/{}/財務報告_2026.xlsx",
            added.id
        )
    );

    // In parts of the size the app sends.
    let large: Vec<u8> = (0..=250u8).cycle().take(LARGE).collect();
    let mut upload = None;
    let mut offset = 0;
    let path_of_large = loop {
        let end = LARGE.min(offset + PART);
        let part = AddChatFile {
            upload: upload.clone(),
            offset: Some(u32::try_from(offset).unwrap()),
            total: Some(u32::try_from(LARGE).unwrap()),
            ..add(&chats, "scan.pdf", &large[offset..end])
        };
        let answer = chats.app.call::<method::ChatAddFile>(part).await.unwrap();
        assert!(upload.as_ref().is_none_or(|id| *id == answer.id));
        let Some(next) = answer.next else {
            assert_eq!(end, LARGE);
            break answer.path.unwrap();
        };
        assert_eq!((next as usize, answer.path), (end, None));
        upload = Some(answer.id);
        offset = end;
    };
    assert!(path_of_large.ends_with("/scan.pdf"), "{path_of_large}");

    let held = attachments(chats.daemon.paths.data_dir(), chats.instance).unwrap();
    assert_eq!(
        held.iter().map(|(path, _)| path).collect::<Vec<_>>(),
        [&path, &path_of_large]
    );
    assert_eq!(held[0].1, b"PK\x03\x04sheet");
    assert!(held[1].1 == large, "the parts, in order");

    let nowhere = AddChatFile {
        instance: "0194e3a0-0000-7000-8000-000000000009".parse().unwrap(),
        ..add(&chats, "a.txt", b"a")
    };
    let unknown = chats
        .app
        .call::<method::ChatAddFile>(nowhere)
        .await
        .unwrap_err();
    assert_eq!(unknown.code, ErrorCode::NotFound);
    chats.stop().await;
}
