//! What this computer knows to be secret and masks wherever it shows up: the hidden proxies'
//! addresses, credentials and node settings, and the home folder. The signed-in person's own
//! email stays, so support can answer them.

use cm_model::redact::Known;
use secrecy::ExposeSecret;
use serde_json::Value;

use crate::daemon::Daemon;
use crate::hidden_proxy::{self, HiddenProxy};

/// Strings of a node's settings that are worth masking: addresses, ids and keys, not the
/// short words every node shares (`tcp`, `tls`, `chrome`).
const MIN_NODE_VALUE: usize = 6;
/// Who a node is used as: masked whatever it looks like.
const ACCOUNT_FIELDS: &[&str] = &["user", "pass", "password", "auth"];

pub(super) async fn gather(daemon: &Daemon) -> Known {
    let own_email = daemon.auth.status().user.map(|user| user.email);
    let mut homes = vec![
        daemon.shortcuts.home().display().to_string(),
        daemon.mcp.home().display().to_string(),
    ];
    if let Ok(home) = cm_platform::user_home_dir() {
        homes.push(home.display().to_string());
    }
    Known {
        own_email,
        homes,
        hidden: hidden_values(daemon).await,
    }
}

async fn hidden_values(daemon: &Daemon) -> Vec<String> {
    let ids = match daemon.store.call(|store| store.hidden_proxies()).await {
        Ok(ids) => ids,
        Err(error) => {
            tracing::warn!(code = %error.code, "could not list hidden proxies for a report");
            return Vec::new();
        }
    };
    let mut values = Vec::new();
    for id in ids {
        match hidden_proxy::load(&daemon.secrets, id).await {
            Ok(proxy) => values.extend(values_of(&proxy)),
            Err(error) => {
                tracing::debug!(code = %error.code, "a hidden proxy could not be read for a report");
            }
        }
    }
    values
}

fn values_of(proxy: &HiddenProxy) -> Vec<String> {
    let mut values = vec![proxy.host.to_string()];
    if let Some(credentials) = &proxy.credentials {
        values.push(credentials.username.clone());
        values.push(credentials.password.expose_secret().to_owned());
    }
    if let Some(core) = &proxy.core {
        strings(&core.value(), &mut values);
    }
    values
}

fn strings(value: &Value, into: &mut Vec<String>) {
    match value {
        Value::String(text) => {
            let is_specific = text.chars().count() >= MIN_NODE_VALUE
                && text
                    .chars()
                    .any(|c| c.is_ascii_digit() || matches!(c, '.' | ':' | '/' | '='));
            if is_specific || text.chars().count() >= 16 {
                into.push(text.clone());
            }
        }
        Value::Array(items) => items.iter().for_each(|item| strings(item, into)),
        Value::Object(fields) => {
            for (name, field) in fields {
                match field {
                    Value::String(text) if ACCOUNT_FIELDS.contains(&name.as_str()) => {
                        into.push(text.clone());
                    }
                    _ => strings(field, into),
                }
            }
        }
        Value::Null | Value::Bool(_) | Value::Number(_) => {}
    }
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    #[test]
    fn node_settings_give_their_specific_strings() {
        let mut values = Vec::new();
        strings(
            &json!({
                "protocol": "vless",
                "settings": {"vnext": [{"address": "node.corp.test", "port": 443,
                    "users": [{"id": "5f8c2a1e-0000-4000-8000-1234567890ab", "flow": "xtls-rprx-vision"}]}]},
                "streamSettings": {"network": "tcp", "security": "reality",
                    "realitySettings": {"publicKey": "Zx9fK2mQ8sL4", "shortId": "6ba85179", "fingerprint": "chrome"}}
            }),
            &mut values,
        );
        values.sort();
        assert_eq!(
            values,
            [
                "5f8c2a1e-0000-4000-8000-1234567890ab",
                "6ba85179",
                "Zx9fK2mQ8sL4",
                "node.corp.test",
                "xtls-rprx-vision",
            ]
        );
    }

    #[test]
    fn a_socks5_servers_account_is_masked_behind_a_front_node_too() {
        let mut values = Vec::new();
        strings(
            &json!({"outbounds": [
                {"protocol": "socks", "settings": {"address": "exit.corp.test", "port": 1080,
                    "user": "exit-user", "pass": "word"},
                    "streamSettings": {"sockopt": {"dialerProxy": "proxy-1"}}},
                {"protocol": "shadowsocks", "settings": {"address": "front.corp.test",
                    "port": 8388, "method": "aes-128-gcm", "password": "front"}}
            ]}),
            &mut values,
        );
        for secret in [
            "exit.corp.test",
            "exit-user",
            "word",
            "front.corp.test",
            "front",
        ] {
            assert!(values.iter().any(|value| value == secret), "{secret}");
        }
    }
}
