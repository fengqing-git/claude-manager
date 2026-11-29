//! Stream regression only: this fake runtime does not prove real Claude image acceptance.
#![cfg(all(feature = "fake", unix))]

mod common;

use bytes::Bytes;
use cm_client::SessionEvent;
use cm_proto::{AttachParams, Program, TerminalEnv};
use common::{TestDaemon, project_dir, ready_instance, share};

#[tokio::test]
async fn image_rejection_stays_on_its_stream_and_does_not_break_text_input() {
    let daemon = TestDaemon::start().await;
    let client = daemon.client().await;
    let id = ready_instance(&client, "Work").await.instance.id;
    let project = project_dir();
    share(&client, project.path(), id).await;
    let mut session = cm_client::attach(
        &daemon.options(),
        AttachParams {
            instance: "Work".into(),
            program: Program::Shell {
                argv: Some(vec!["cat".into()]),
            },
            cwd: project.path().to_str().unwrap().into(),
            tty: None,
            env: TerminalEnv::default(),
            origin: "isolated image protocol regression".into(),
            clipboard: false,
            sub_session: false,
        },
    )
    .await
    .unwrap();
    tokio::time::timeout(common::WAIT, async {
        loop {
            match session.next_event().await {
                Some(SessionEvent::Ready) => break,
                Some(SessionEvent::Progress(_)) => {}
                other => panic!("the isolated shell did not become ready: {other:?}"),
            }
        }
    })
    .await
    .unwrap();
    let control = session.control();
    control
        .paste_image(
            9,
            Bytes::from_static(b"synthetic PNG must never become shell input"),
        )
        .await
        .unwrap();
    match tokio::time::timeout(common::WAIT, session.next_event())
        .await
        .unwrap()
    {
        Some(SessionEvent::ImagePasted { id, error }) => {
            assert_eq!(id, 9);
            assert!(error.is_some());
        }
        other => panic!("unexpected event while rejecting image: {other:?}"),
    }
    control
        .send_input(Bytes::from_static(b"ordinary text"))
        .await
        .unwrap();
    control.eof().await.unwrap();
    let mut text = Vec::new();
    tokio::time::timeout(common::WAIT, async {
        loop {
            match session.next_event().await {
                Some(SessionEvent::Stdout(bytes)) => text.extend_from_slice(&bytes),
                Some(SessionEvent::Exit(status)) => {
                    assert_eq!(status.shell_code(), 0);
                    break;
                }
                other => panic!("text no longer works after image rejection: {other:?}"),
            }
        }
    })
    .await
    .unwrap();
    assert_eq!(text, b"ordinary text");
    daemon.stop().await;
}
