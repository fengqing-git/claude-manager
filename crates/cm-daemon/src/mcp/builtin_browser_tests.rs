use super::tests::fixture;
use super::*;
use tokio_util::sync::CancellationToken;

#[tokio::test]
async fn fresh_builtin_browser_is_visible_and_opt_in_survives_catalog_reload() {
    let fixture = fixture().await;
    let listed = fixture.host.list().await.unwrap();
    let browser = listed
        .servers
        .iter()
        .find(|server| server.id == devtools::ID)
        .unwrap();
    assert_eq!(browser.name, devtools::NAME);
    assert_eq!(browser.source, cm_proto::McpSource::BuiltIn);
    assert!(browser.disabled_for.contains(&fixture.sharing));
    assert!(browser.disabled_for.contains(&fixture.lonely));

    fixture
        .host
        .set_enabled(devtools::ID, fixture.sharing, true)
        .await
        .unwrap();
    let loaded = fixture.host.load(false).await.unwrap();
    assert!(loaded.catalog.is_enabled(devtools::ID, fixture.sharing));
    assert!(!loaded.catalog.is_enabled(devtools::ID, fixture.lonely));
    let rows = fixture
        .store
        .call(|store| store.mcp_enabled())
        .await
        .unwrap();
    assert_eq!(rows.len(), 1);
    assert_eq!(rows[0].server, devtools::ID);
    assert_eq!(rows[0].instance, fixture.sharing);

    let cancel = CancellationToken::new();
    let _connection = fixture
        .host
        .devtools
        .connected(
            fixture.sharing,
            fixture.host.devtools.epoch(fixture.sharing),
            cancel.clone(),
        )
        .unwrap();
    fixture
        .host
        .set_enabled(devtools::ID, fixture.sharing, false)
        .await
        .unwrap();
    assert!(cancel.is_cancelled());
    let loaded = fixture.host.load(false).await.unwrap();
    assert!(!loaded.catalog.is_enabled(devtools::ID, fixture.sharing));
    assert!(
        fixture
            .store
            .call(|store| store.mcp_enabled())
            .await
            .unwrap()
            .is_empty()
    );
}
