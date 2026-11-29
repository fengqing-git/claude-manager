use super::super::runtime_cdp::Cdp;
use super::Result;
use super::checks::fresh;
use super::protocol::Config;
use cm_model::InstanceId;
use cm_netstack::{NetStack, ProxyConfig};
use serde_json::{Value, json};
use std::time::Duration;

pub(super) async fn fresh_route(
    cdp: &mut Cdp,
    session: &str,
    config: &Config,
    scope: (InstanceId, u8, &str),
    network: &NetStack,
    proxy: ProxyConfig,
) -> Result<Value> {
    let (account, phase, step) = scope;
    let token = config.begin_route(account, phase, step).await?;
    network.set_proxy(proxy);
    let mut fetched = Value::Null;
    for attempt in 0..3 {
        fetched = fresh(cdp, session, config, &format!("{token}{attempt}")).await?;
        config
            .observe(
                account,
                phase,
                "network",
                &json!({"step":"proxy_route_fetch",
            "route_step":step,"attempt":attempt,"fetch":fetched}),
            )
            .await?;
        if fetched == json!({"ok":true,"contains_marker":true,"status":200}) {
            break;
        }
        tokio::time::sleep(Duration::from_millis(200)).await;
    }
    config.finish_route(&token, fetched).await
}
