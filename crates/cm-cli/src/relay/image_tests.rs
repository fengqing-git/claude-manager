use std::collections::VecDeque;

use tokio::sync::mpsc;

use super::*;

#[derive(Debug, PartialEq, Eq)]
enum Sent {
    Data(Vec<u8>),
    Image(u32),
}

#[derive(Clone)]
struct FakeSink {
    sent: Arc<Mutex<Vec<Sent>>>,
    submitted: mpsc::UnboundedSender<u32>,
}

impl Sink for FakeSink {
    async fn data(&self, bytes: Bytes) -> Result<(), ApiError> {
        self.sent.lock().unwrap().push(Sent::Data(bytes.to_vec()));
        Ok(())
    }

    async fn image(&self, id: u32, _bytes: Bytes) -> Result<(), ApiError> {
        self.sent.lock().unwrap().push(Sent::Image(id));
        self.submitted.send(id).unwrap();
        Ok(())
    }
}

fn fixture() -> (FakeSink, mpsc::UnboundedReceiver<u32>) {
    let (submitted, receiver) = mpsc::unbounded_channel();
    (
        FakeSink {
            sent: Arc::default(),
            submitted,
        },
        receiver,
    )
}

async fn png() -> Result<Option<Bytes>, ()> {
    Ok(Some(Bytes::from_static(b"synthetic image")))
}

#[tokio::test]
async fn enter_waits_for_the_same_image_acknowledgment() {
    let (sink, mut submitted) = fixture();
    let observed = sink.sent.clone();
    let mut images = Images::default();
    let replies = images.replies.clone();
    let task = tokio::spawn(async move {
        images
            .send(Bytes::from_static(b"before\x16\r"), &sink, png, |_| {})
            .await
    });
    let id = submitted.recv().await.unwrap();
    assert_eq!(
        *observed.lock().unwrap(),
        [Sent::Data(b"before".to_vec()), Sent::Image(id)]
    );
    assert!(!replies.finish(id + 1, None));
    assert!(!task.is_finished());
    assert!(replies.finish(id, None));
    assert_eq!(task.await.unwrap(), Ok(()));
    assert_eq!(
        observed.lock().unwrap().last(),
        Some(&Sent::Data(b"\r".to_vec()))
    );
    assert!(!replies.finish(id, None));
}

#[tokio::test]
async fn missing_images_and_read_errors_leave_the_session_usable() {
    let (sink, _) = fixture();
    let mut images = Images::default();
    let mut captures = VecDeque::from([Err(()), Ok(None)]);
    let mut warnings = Vec::new();
    images
        .send(
            Bytes::from_static(b"\x16a\x16b"),
            &sink,
            || std::future::ready(captures.pop_front().unwrap()),
            |warning| warnings.push(warning),
        )
        .await
        .unwrap();
    assert_eq!(warnings, [Warning::Capture]);
    assert_eq!(
        *sink.sent.lock().unwrap(),
        [
            Sent::Data(b"a".to_vec()),
            Sent::Data(b"\x16".to_vec()),
            Sent::Data(b"b".to_vec())
        ]
    );
}

#[tokio::test]
async fn rejected_images_release_later_input_and_do_not_reuse_ids() {
    let (sink, mut submitted) = fixture();
    let observed = sink.sent.clone();
    let mut images = Images::default();
    let replies = images.replies.clone();
    let warnings = Arc::new(Mutex::new(Vec::new()));
    let seen = warnings.clone();
    let task = tokio::spawn(async move {
        images
            .send(Bytes::from_static(b"\x16a\x16\r"), &sink, png, |warning| {
                warnings.lock().unwrap().push(warning);
            })
            .await
    });
    let first = submitted.recv().await.unwrap();
    assert!(replies.finish(
        first,
        Some(ApiError::invalid_request("test-only rejection"))
    ));
    let second = submitted.recv().await.unwrap();
    assert_ne!(first, second);
    assert!(!replies.finish(first, None));
    assert!(!task.is_finished());
    assert!(replies.finish(second, None));
    assert_eq!(task.await.unwrap(), Ok(()));
    assert_eq!(*seen.lock().unwrap(), [Warning::Rejected]);
    assert_eq!(
        *observed.lock().unwrap(),
        [
            Sent::Image(first),
            Sent::Data(b"a".to_vec()),
            Sent::Image(second),
            Sent::Data(b"\r".to_vec())
        ]
    );
}

#[tokio::test(start_paused = true)]
async fn an_unconfirmed_image_never_releases_the_following_enter() {
    let (sink, mut submitted) = fixture();
    let observed = sink.sent.clone();
    let mut images = Images::default();
    let replies = images.replies.clone();
    let task = tokio::spawn(async move {
        images
            .send(Bytes::from_static(b"\x16\r"), &sink, png, |_| {})
            .await
    });
    let id = submitted.recv().await.unwrap();
    tokio::time::advance(ACK_LIMIT + Duration::from_secs(1)).await;
    assert_eq!(task.await.unwrap(), Err(Error::Timeout));
    assert_eq!(*observed.lock().unwrap(), [Sent::Image(id)]);
    assert!(!replies.finish(id, None));
}

#[tokio::test]
async fn dropping_an_image_task_never_sends_queued_input() {
    let (sink, mut submitted) = fixture();
    let observed = sink.sent.clone();
    let mut images = Images::default();
    let replies = images.replies.clone();
    let task = tokio::spawn(async move {
        images
            .send(Bytes::from_static(b"\x16\r"), &sink, png, |_| {})
            .await
    });
    let id = submitted.recv().await.unwrap();
    task.abort();
    assert!(task.await.unwrap_err().is_cancelled());
    assert!(!replies.finish(id, None));
    assert_eq!(*observed.lock().unwrap(), [Sent::Image(id)]);
}

#[tokio::test]
async fn bracketed_paste_does_not_read_the_local_clipboard() {
    let (sink, _) = fixture();
    let mut images = Images::default();
    for bytes in [b"\x1b[2".as_slice(), b"00~a\x16b\r\x1b[201", b"~"] {
        images
            .send(
                Bytes::copy_from_slice(bytes),
                &sink,
                || async { panic!("bracketed paste must never read a clipboard") },
                |_| {},
            )
            .await
            .unwrap();
    }
    let sent: Vec<u8> = sink
        .sent
        .lock()
        .unwrap()
        .iter()
        .flat_map(|sent| match sent {
            Sent::Data(bytes) => bytes.clone(),
            Sent::Image(_) => panic!("unexpected image"),
        })
        .collect();
    assert_eq!(sent, b"\x1b[200~a\x16b\r\x1b[201~");
}

#[tokio::test(start_paused = true)]
async fn split_windows_alt_v_waits_for_image_ack_before_forwarding_enter() {
    let (sink, mut submitted) = fixture();
    let observed = sink.sent.clone();
    let mut images = Images {
        parser: Parser::new(true),
        ..Images::default()
    };
    images
        .send(Bytes::from_static(b"before\x1b"), &sink, png, |_| {})
        .await
        .unwrap();
    assert_eq!(*observed.lock().unwrap(), [Sent::Data(b"before".to_vec())]);
    assert!(images.escape_deadline().is_some());
    let replies = images.replies.clone();
    let task = tokio::spawn(async move {
        images
            .send(Bytes::from_static(b"v\r"), &sink, png, |_| {})
            .await
    });
    let id = submitted.recv().await.unwrap();
    assert_eq!(
        *observed.lock().unwrap(),
        [Sent::Data(b"before".to_vec()), Sent::Image(id)]
    );
    assert!(replies.finish(id, None));
    assert_eq!(task.await.unwrap(), Ok(()));
    assert_eq!(
        observed.lock().unwrap().last(),
        Some(&Sent::Data(b"\r".to_vec()))
    );
}

#[tokio::test]
async fn windows_alt_v_without_an_image_preserves_the_original_key_sequence() {
    let (sink, _) = fixture();
    let mut images = Images {
        parser: Parser::new(true),
        ..Images::default()
    };
    images
        .send(
            Bytes::from_static(b"\x1bv"),
            &sink,
            || async { Ok(None) },
            |_| {},
        )
        .await
        .unwrap();
    assert_eq!(*sink.sent.lock().unwrap(), [Sent::Data(b"\x1bv".to_vec())]);
}

#[tokio::test(start_paused = true)]
async fn an_expired_escape_is_forwarded_before_a_later_v_without_reading_clipboard() {
    let (sink, _) = fixture();
    let mut images = Images {
        parser: Parser::new(true),
        ..Images::default()
    };
    images
        .send(
            Bytes::from_static(b"\x1b"),
            &sink,
            || async { panic!("an Escape key is not image paste") },
            |_| {},
        )
        .await
        .unwrap();
    assert!(sink.sent.lock().unwrap().is_empty());
    tokio::time::advance(ESCAPE_LIMIT).await;
    images
        .send(
            Bytes::from_static(b"v"),
            &sink,
            || async { panic!("a later v is not image paste") },
            |_| {},
        )
        .await
        .unwrap();
    assert_eq!(
        *sink.sent.lock().unwrap(),
        [Sent::Data(b"\x1b".to_vec()), Sent::Data(b"v".to_vec())]
    );
    assert!(images.escape_deadline().is_none());
}
