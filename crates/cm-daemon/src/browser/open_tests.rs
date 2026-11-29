use super::*;
use std::time::Duration;
use tokio::time::timeout;

#[tokio::test]
async fn preparing_an_open_counts_as_busy_until_every_permit_is_dropped() {
    let fixture = Fixture::new();
    let first = fixture.browsers.begin_open().await.unwrap();
    let second = fixture.browsers.begin_open().await.unwrap();
    assert!(fixture.browsers.is_busy());
    assert_eq!(fixture.browsers.active.load(Ordering::SeqCst), 2);
    drop(first);
    assert!(fixture.browsers.is_busy());
    drop(second);
    assert!(!fixture.browsers.is_busy());
}

#[tokio::test]
async fn pause_waits_for_open_preparation_before_stopping_and_resuming() {
    let fixture = Fixture::new();
    fixture.open(0).await;
    let preparing = fixture.browsers.begin_open().await.unwrap();
    let pause = fixture.browsers.pause();
    tokio::pin!(pause);
    assert!(futures::poll!(&mut pause).is_pending());
    assert_eq!(fixture.counts.closes.load(Ordering::SeqCst), 0);
    drop(preparing);
    let paused = timeout(Duration::from_secs(1), &mut pause).await.unwrap();
    fixture.browsers.close_all().await.unwrap();
    assert!(!fixture.browsers.is_busy());
    assert_eq!(fixture.counts.closes.load(Ordering::SeqCst), 1);
    let next = fixture.browsers.begin_open();
    tokio::pin!(next);
    assert!(futures::poll!(&mut next).is_pending());
    drop(paused);
    let permit = timeout(Duration::from_secs(1), next)
        .await
        .unwrap()
        .unwrap();
    assert!(fixture.browsers.is_busy());
    drop(permit);
    assert!(!fixture.browsers.is_busy());
    assert_eq!(fixture.open(0).await.state, BrowserState::Running);
    fixture.browsers.shutdown().await.unwrap();
}

#[tokio::test]
async fn shutdown_waits_for_open_preparation_and_rejects_new_permits() {
    let fixture = Fixture::new();
    fixture.open(0).await;
    let preparing = fixture.browsers.begin_open().await.unwrap();
    let shutdown = fixture.browsers.shutdown();
    tokio::pin!(shutdown);
    assert!(futures::poll!(&mut shutdown).is_pending());
    assert_eq!(fixture.counts.closes.load(Ordering::SeqCst), 0);
    drop(preparing);
    timeout(Duration::from_secs(1), shutdown)
        .await
        .unwrap()
        .unwrap();
    assert!(!fixture.browsers.is_busy());
    assert_eq!(fixture.counts.closes.load(Ordering::SeqCst), 1);
    assert!(fixture.browsers.begin_open().await.is_err());
}

#[tokio::test]
async fn an_admitted_open_finishes_while_a_writer_waits_without_reentering_the_lock() {
    let fixture = Fixture::new();
    let preparing = fixture.browsers.begin_open().await.unwrap();
    let pause = fixture.browsers.pause();
    tokio::pin!(pause);
    assert!(futures::poll!(&mut pause).is_pending());
    let instance = fixture.instances[0].clone();
    let opened = timeout(
        Duration::from_secs(1),
        preparing.open(
            instance.clone(),
            fixture.store.browser_identity(instance.id).unwrap(),
            Arc::clone(&fixture.network),
            None,
            None,
        ),
    )
    .await
    .expect("an admitted open must not reacquire a read lock behind the queued writer")
    .unwrap();
    assert_eq!(opened.state, BrowserState::Running);
    assert_eq!(fixture.browsers.active.load(Ordering::SeqCst), 1);
    let paused = timeout(Duration::from_secs(1), pause).await.unwrap();
    fixture.browsers.close_all().await.unwrap();
    assert_eq!(fixture.counts.launches.load(Ordering::SeqCst), 1);
    assert_eq!(fixture.counts.closes.load(Ordering::SeqCst), 1);
    assert!(!fixture.browsers.is_busy());
    drop(paused);
}
