//! What stands for a hidden proxy's real node where it must not show: in exit tokens and in
//! errors.

use cm_proto::ApiError;
use serde_json::Value;
use zeroize::Zeroizing;

use crate::proxy_upstream::Upstream;

/// Shortest text taken out of errors; shorter ones would mangle ordinary words.
const SCRUBBED_WORD: usize = 3;

/// Fields of an Xray node whose text names its server or opens it, and the `Host` header, which
/// may be in any letter case.
const NODE_WORDS: &[&str] = &[
    "address",
    "endpoint",
    "serverName",
    "host",
    "path",
    "serviceName",
    "id",
    "user",
    "pass",
    "password",
    "auth",
    "secretKey",
    "publicKey",
    "preSharedKey",
    "shortId",
    "spiderX",
    "email",
];

/// A hidden proxy's real node, which its exit tokens are keyed by and its errors are scrubbed
/// of. Never the local endpoint Xray listens on, which changes with every launch and says
/// nothing about the node.
pub(crate) struct Node {
    key: Zeroizing<Vec<u8>>,
    /// Text taken out of errors, longest first.
    words: Vec<Zeroizing<String>>,
}

impl Node {
    /// A SOCKS5 proxy dialed directly.
    pub(crate) fn socks(config: &cm_instance::ProxyConfig) -> Self {
        let mut key = Zeroizing::new(Vec::new());
        key.extend_from_slice(config.host.as_bytes());
        key.extend_from_slice(&config.port.to_be_bytes());
        let mut words = vec![
            format!("{}:{}", config.host, config.port),
            config.host.clone(),
            format!(":{}", config.port),
        ];
        if let Some(auth) = &config.auth {
            key.push(0);
            key.extend_from_slice(auth.username.as_bytes());
            key.push(0);
            key.extend_from_slice(auth.password.as_bytes());
            words.push(auth.username.clone());
        }
        Self::new(key, words)
    }

    /// The node behind `upstream`, whatever it connects through.
    pub(crate) fn of(upstream: &Upstream) -> Self {
        match upstream {
            Upstream::Socks(config) => Self::socks(config),
            Upstream::Core(core) => {
                let mut words = Vec::new();
                collect_words(&core.spec.value(), None, &mut words);
                Self::new(Zeroizing::new(core.key.to_vec()), words)
            }
        }
    }

    fn new(key: Zeroizing<Vec<u8>>, words: Vec<String>) -> Self {
        let mut words: Vec<Zeroizing<String>> = words
            .into_iter()
            .filter(|word| word.chars().count() >= SCRUBBED_WORD)
            .map(Zeroizing::new)
            .collect();
        words.sort_by_key(|word| std::cmp::Reverse(word.len()));
        words.dedup();
        Self { key, words }
    }

    /// What stands for the exit address `ip` seen through this node: the same for the same
    /// address through the same node, so a change still shows (the time zone follows it),
    /// but keyed with the node's own secret settings, so it does not give the address away.
    pub(crate) fn exit_token(&self, ip: std::net::IpAddr) -> String {
        use hmac::{Hmac, KeyInit, Mac};
        let Ok(mut mac) = Hmac::<sha2::Sha256>::new_from_slice(&self.key) else {
            return "managed".to_owned();
        };
        mac.update(ip.to_string().as_bytes());
        let digest = mac.finalize().into_bytes();
        let hex: String = digest[..8]
            .iter()
            .map(|byte| format!("{byte:02x}"))
            .collect();
        format!("managed-{hex}")
    }

    /// `error` without the node's address, user name or keys in the message or any
    /// parameter, whatever produced the text.
    pub(crate) fn scrub(&self, mut error: ApiError) -> ApiError {
        let clean = |text: &str| {
            self.words.iter().fold(text.to_owned(), |text, word| {
                text.replace(word.as_str(), "…")
            })
        };
        error.message = clean(&error.message);
        for value in error.params.values_mut() {
            *value = clean(value);
        }
        error
    }
}

/// Text under [`NODE_WORDS`] anywhere in a node, and its server's address and port in the
/// forms errors write them.
fn collect_words(value: &Value, key: Option<&str>, words: &mut Vec<String>) {
    let is_word =
        key.is_some_and(|key| NODE_WORDS.iter().any(|word| word.eq_ignore_ascii_case(key)));
    match value {
        Value::String(text) if is_word => {
            if key == Some("endpoint")
                && let Some((host, port)) = text.rsplit_once(':')
            {
                words.push(
                    host.trim_start_matches('[')
                        .trim_end_matches(']')
                        .to_owned(),
                );
                words.push(format!(":{port}"));
            }
            words.push(text.clone());
        }
        Value::Array(items) => {
            for item in items {
                collect_words(item, key, words);
            }
        }
        Value::Object(fields) => {
            if let Some(port) = fields.get("port").and_then(Value::as_u64) {
                words.push(format!(":{port}"));
                if let Some(address) = fields.get("address").and_then(Value::as_str) {
                    words.push(format!("{address}:{port}"));
                }
            }
            for (key, field) in fields {
                collect_words(field, Some(key), words);
            }
        }
        _ => {}
    }
}

#[cfg(test)]
mod tests {
    use cm_proto::ErrorCode;

    use super::*;
    use crate::proxy_upstream::CoreUpstream;

    const UUID: &str = "b831381d-6324-4d53-ad4f-8cda48b30811";

    fn core(link: &str) -> Upstream {
        let parsed = cm_proxy_link::parse(link).unwrap();
        let cm_proxy_link::LinkSecret::Core(spec) = parsed.secret else {
            panic!("expected a node");
        };
        Upstream::Core(CoreUpstream {
            key: crate::proxy_upstream::key_of(&spec),
            spec,
            label: "managed-0123".into(),
        })
    }

    fn vless(server: &str) -> String {
        format!(
            "vless://{UUID}@{server}:8443?encryption=none&security=tls&sni=sni.example.com\
             &type=ws&path=%2Fsecret-path&host=cdn.example.com"
        )
    }

    #[test]
    fn a_node_keys_its_exit_tokens_by_its_own_settings() {
        let ip: std::net::IpAddr = "203.0.113.7".parse().unwrap();
        let first = Node::of(&core(&vless("node.example.com")));
        let again = Node::of(&core(&vless("node.example.com")));
        let other = Node::of(&core(&vless("other.example.com")));
        let token = first.exit_token(ip);
        assert!(token.starts_with("managed-") && !token.contains("203"));
        assert_eq!(token, again.exit_token(ip));
        assert_ne!(token, other.exit_token(ip));
        // The local endpoint a core listens on says nothing and changes with every launch.
        let local = cm_instance::ProxyConfig {
            host: "127.0.0.1".into(),
            port: 50_123,
            auth: None,
        };
        assert_ne!(token, Node::socks(&local).exit_token(ip));
    }

    #[test]
    fn errors_lose_the_node_server_and_secrets() {
        let node = Node::of(&core(&vless("node.example.com")));
        let error = ApiError::new(
            ErrorCode::ProxyUnreachable,
            format!("dial node.example.com:8443 as {UUID} via /secret-path failed"),
        )
        .with_param("detail", "tls: sni.example.com rejected cdn.example.com")
        .with_param("proxy", "managed-0123");
        let shown = format!("{:?}", node.scrub(error));
        for secret in [
            "node.example.com",
            "8443",
            UUID,
            "secret-path",
            "sni.example.com",
            "cdn.example.com",
        ] {
            assert!(!shown.contains(secret), "{shown}");
        }
        assert!(shown.contains("managed-0123"), "{shown}");
    }

    #[test]
    fn errors_lose_the_host_header_in_any_letter_case() {
        for header in ["Host", "HOST", "host"] {
            let node = Node::of(&core(&format!(
                r#"{{"protocol":"vmess","settings":{{"address":"node.example.com","port":443,"id":"{UUID}"}},
                   "streamSettings":{{"network":"ws","wsSettings":{{"headers":{{"{header}":"cdn.example.com"}}}}}}}}"#
            )));
            let error = ApiError::new(
                ErrorCode::ProxyUnreachable,
                "no answer from cdn.example.com",
            );
            let shown = format!("{:?}", node.scrub(error));
            assert!(!shown.contains("cdn.example.com"), "{header}: {shown}");
        }
    }

    #[test]
    fn errors_lose_a_wireguard_peer_and_keys() {
        let private = "SDAS2cLqYO9txuevpyXnh6vRV7myDsQXogTENJ56+0s=";
        let public = "DFaAZXfIMjntGbtVogXHCWMTKQqlGWcdsuOdDo8hAcs=";
        let node = Node::of(&core(&format!(
            r#"{{"protocol":"wireguard","settings":{{"secretKey":"{private}","address":["10.0.0.2/32"],"peers":[{{"publicKey":"{public}","endpoint":"wg.example.com:51820"}}]}}}}"#
        )));
        let error = ApiError::new(
            ErrorCode::ProxyUnreachable,
            format!("handshake with wg.example.com:51820 using {public} failed"),
        )
        .with_param("detail", format!("dial wg.example.com:51820 key {private}"));
        let shown = format!("{:?}", node.scrub(error));
        for secret in ["wg.example.com", "51820", private, public] {
            assert!(!shown.contains(secret), "{shown}");
        }
    }
}
