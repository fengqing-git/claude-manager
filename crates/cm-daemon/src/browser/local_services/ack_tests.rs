use super::*;

// Paused time: the guard trips only when every task is stuck waiting, not when a busy test run
// slows the in-memory store's migrations past it.
#[tokio::test(start_paused = true)]
async fn native_control_applies_the_exact_flat_snapshot_before_replying_to_the_ui() {
    tokio::time::timeout(std::time::Duration::from_secs(2), control_roundtrip(false))
        .await
        .unwrap();
}

#[tokio::test(start_paused = true)]
async fn a_foreign_core_ack_closes_only_that_connection_and_denies_its_rules() {
    tokio::time::timeout(std::time::Duration::from_secs(2), control_roundtrip(true))
        .await
        .unwrap();
}

async fn control_roundtrip(foreign_ack: bool) {
    use crate::browser::control;
    use serde_json::json;

    let (service, first, _) = fixture();
    let stop = CancellationToken::new();
    let core = service
        .prepare_core(first, CoreGate::RequestContextV1, stop.clone())
        .await
        .unwrap()
        .unwrap();
    let policy = Arc::new(PolicyControl::default());
    let (daemon_io, mut core_io) = tokio::io::duplex(4096);
    let (reader, writer) = tokio::io::split(daemon_io);
    let applying = tokio::spawn(Arc::clone(&policy).run(
        core,
        Arc::new(tokio::sync::Mutex::new(writer)),
        stop.clone(),
    ));
    let reading = tokio::spawn({
        let stop = stop.clone();
        async move {
            let result = read_control_frames(reader, None, Some(policy)).await;
            stop.cancel();
            result
        }
    });
    let changed = tokio::spawn({
        let service = Arc::clone(&service);
        async move {
            service
                .set(BrowserLocalServiceRecord {
                    instance: first,
                    target: Target::Guest,
                    port: 3000,
                    enabled: true,
                })
                .await
        }
    });
    let request = control::read(&mut core_io).await.unwrap();
    assert_eq!(request.as_object().unwrap().len(), 6);
    assert_eq!(request["op"], "local_policy");
    assert_eq!(request["local_guest_ports"], json!([3000]));
    assert_eq!(request["local_host_ports"], json!([]));
    assert!(!changed.is_finished());
    let revision = request["local_revision"].as_u64().unwrap();
    let reply = json!({"v":1,"event":"local_policy","id":request["id"],
        "revision":revision + u64::from(foreign_ack),"ok":true});
    control::write(&mut core_io, &serde_json::to_vec(&reply).unwrap())
        .await
        .unwrap();
    assert_eq!(changed.await.unwrap().is_err(), foreign_ack);
    assert_eq!(stop.is_cancelled(), foreign_ack);
    let (access, _, _) = access(&service, first);
    assert_eq!(
        access
            .check(endpoint(Target::Guest, 3000), Source::BrowserNavigation)
            .is_ok(),
        !foreign_ack
    );
    access.close().await.unwrap();
    stop.cancel();
    drop(core_io);
    let _ = reading.await.unwrap();
    let result = applying.await.unwrap();
    assert_eq!(result.is_err(), foreign_ack);
}

#[tokio::test]
async fn permission_changes_wait_for_the_registered_core_to_apply_the_exact_snapshot() {
    let (service, first, _) = fixture();
    let stop = CancellationToken::new();
    assert!(
        service
            .prepare_core(first, CoreGate::Disabled, stop.clone())
            .await
            .unwrap()
            .is_none()
    );
    let mut prepared = service
        .prepare_core(first, CoreGate::RequestContextV1, stop.clone())
        .await
        .unwrap()
        .unwrap();
    assert!(prepared.snapshot.guest_ports.is_empty());
    assert!(prepared.snapshot.host_ports.is_empty());
    let destination = endpoint(Target::Guest, 3000);
    let changing = tokio::spawn({
        let service = Arc::clone(&service);
        async move {
            permit(&service, first, destination, true).await;
        }
    });
    let update = prepared.updates.recv().await.unwrap();
    assert_eq!(update.snapshot.guest_ports, vec![3000]);
    assert!(update.snapshot.revision > prepared.snapshot.revision);
    assert!(!changing.is_finished());
    update.applied.send(true).unwrap();
    changing.await.unwrap();
    assert!(!stop.is_cancelled());
    let changing = tokio::spawn({
        let service = Arc::clone(&service);
        async move {
            permit(&service, first, destination, false).await;
        }
    });
    let update = prepared.updates.recv().await.unwrap();
    assert!(update.snapshot.guest_ports.is_empty());
    assert!(!changing.is_finished());
    update.applied.send(true).unwrap();
    changing.await.unwrap();
}

#[tokio::test(start_paused = true)]
async fn a_missing_core_ack_cancels_that_core_and_revokes_cached_permissions() {
    let (service, first, second) = fixture();
    let destination = endpoint(Target::Host, 3000);
    permit(&service, first, destination, true).await;
    permit(&service, second, destination, true).await;
    let stop = CancellationToken::new();
    let mut prepared = service
        .prepare_core(first, CoreGate::RequestContextV1, stop.clone())
        .await
        .unwrap()
        .unwrap();
    let (first_access, _, _) = access(&service, first);
    let (second_access, _, _) = access(&service, second);
    let changing = tokio::spawn({
        let service = Arc::clone(&service);
        async move {
            service
                .set(BrowserLocalServiceRecord {
                    instance: first,
                    target: Target::Guest,
                    port: 4000,
                    enabled: true,
                })
                .await
        }
    });
    let _unanswered = prepared.updates.recv().await.unwrap();
    tokio::time::advance(std::time::Duration::from_secs(10)).await;
    assert!(changing.await.unwrap().is_err());
    assert!(stop.is_cancelled());
    assert!(
        first_access
            .check(destination, Source::BrowserNavigation)
            .is_err()
    );
    assert!(
        second_access
            .check(destination, Source::BrowserNavigation)
            .is_ok()
    );
    first_access.close().await.unwrap();
    second_access.close().await.unwrap();
}
