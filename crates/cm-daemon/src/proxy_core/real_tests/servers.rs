//! The engine servers the core reaches, and the local services behind them.

use std::net::Ipv4Addr;
use std::path::Path;
use std::process::Stdio;
use std::time::Duration;

use serde_json::{Value, json};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpListener;

use super::{EXIT_HOST, EXIT_IP, EXIT_PORT, PROBE_TARGET, Protocol, SERVICES, TUNNEL_DNS};

/// `xray …`, line by line.
fn generate(engine: &Path, args: &[&str]) -> Vec<String> {
    let output =
        cm_platform::std_child_output(std::process::Command::new(engine).args(args).env_clear())
            .unwrap();
    assert!(output.status.success(), "{args:?}");
    String::from_utf8(output.stdout)
        .unwrap()
        .lines()
        .map(str::to_owned)
        .collect()
}

/// A private key and its public key (`x25519` for REALITY, `wg` for WireGuard).
fn key_pair(engine: &Path, kind: &str) -> (String, String) {
    let lines = generate(engine, &[kind]);
    let field = |name: &str| {
        lines
            .iter()
            .find_map(|line| line.strip_prefix(name))
            .unwrap()
            .trim()
            .to_owned()
    };
    (field("PrivateKey:"), field("Password (PublicKey):"))
}

/// A self-signed certificate as the engine takes it, and its SHA-256 for pinning.
fn certificate(engine: &Path) -> (Value, String) {
    let certificate: Value = serde_json::from_str(
        &generate(engine, &["tls", "cert", "--domain", "cm-test.invalid"]).join("\n"),
    )
    .unwrap();
    let body: String = certificate["certificate"]
        .as_array()
        .unwrap()
        .iter()
        .filter_map(Value::as_str)
        .filter(|line| !line.starts_with("-----"))
        .collect();
    let der = base64::Engine::decode(&base64::engine::general_purpose::STANDARD, body).unwrap();
    let pin = sha2::Digest::finalize(<sha2::Sha256 as sha2::Digest>::new_with_prefix(der))
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect();
    (certificate, pin)
}

fn free_tcp_port() -> u16 {
    std::net::TcpListener::bind((Ipv4Addr::LOCALHOST, 0))
        .unwrap()
        .local_addr()
        .unwrap()
        .port()
}

fn free_udp_port() -> u16 {
    std::net::UdpSocket::bind((Ipv4Addr::LOCALHOST, 0))
        .unwrap()
        .local_addr()
        .unwrap()
        .port()
}

/// The services behind the node: the exit address and location over HTTP, and a resolver
/// that answers any question over TCP.
#[derive(Clone, Copy)]
pub(super) struct Services {
    pub(super) http: u16,
    pub(super) dns: u16,
}

pub(super) async fn services() -> Services {
    let http = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).await.unwrap();
    let dns = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).await.unwrap();
    let ports = Services {
        http: http.local_addr().unwrap().port(),
        dns: dns.local_addr().unwrap().port(),
    };
    tokio::spawn(async move {
        while let Ok((mut stream, _)) = http.accept().await {
            tokio::spawn(async move {
                let mut request = Vec::new();
                let mut chunk = [0u8; 1024];
                while !request.windows(4).any(|window| window == b"\r\n\r\n") {
                    match stream.read(&mut chunk).await {
                        Ok(0) | Err(_) => return,
                        Ok(count) => request.extend_from_slice(&chunk[..count]),
                    }
                }
                let request = String::from_utf8_lossy(&request);
                let body = if request.starts_with(&format!("GET /{EXIT_IP}")) {
                    format!(
                        r#"{{"success":true,"ip":"{EXIT_IP}","latitude":35.6,"longitude":139.7,"city":"Tokyo","region":"Tokyo","country":"Japan","country_code":"JP","timezone":{{"id":"Asia/Tokyo"}}}}"#
                    )
                } else {
                    format!("ip={EXIT_IP}\nloc=JP\n")
                };
                let response = format!(
                    "HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
                    body.len()
                );
                let _ = stream.write_all(response.as_bytes()).await;
            });
        }
    });
    tokio::spawn(async move {
        while let Ok((mut stream, _)) = dns.accept().await {
            tokio::spawn(async move {
                let mut length = [0u8; 2];
                while stream.read_exact(&mut length).await.is_ok() {
                    let mut message = vec![0u8; usize::from(u16::from_be_bytes(length))];
                    if stream.read_exact(&mut message).await.is_err() || message.len() < 12 {
                        return;
                    }
                    message[2] |= 0x80;
                    let _ = stream.write_all(&length).await;
                    let _ = stream.write_all(&message).await;
                }
            });
        }
    });
    ports
}

/// The inbounds of an engine server for `protocol`, and the outbound that reaches them.
fn endpoint(engine: &Path, protocol: Protocol) -> (Vec<Value>, Value) {
    let port = if protocol.is_tcp() {
        free_tcp_port()
    } else {
        free_udp_port()
    };
    let mut inbounds = Vec::new();
    let client = match protocol {
        Protocol::VlessReality => {
            let (private_key, public_key) = key_pair(engine, "x25519");
            let (certificate, _) = certificate(engine);
            let uuid = generate(engine, &["uuid"])[0].clone();
            let decoy = free_tcp_port();
            inbounds.push(json!({
                "tag": "in", "listen": "127.0.0.1", "port": port, "protocol": "vless",
                "settings": {"clients": [{"id": uuid, "flow": "xtls-rprx-vision"}], "decryption": "none"},
                "streamSettings": {"network": "tcp", "security": "reality", "realitySettings": {
                    "target": format!("127.0.0.1:{decoy}"), "serverNames": ["cm-test.invalid"],
                    "privateKey": private_key, "shortIds": ["0123abcd"]}},
            }));
            inbounds.push(json!({
                "tag": "decoy", "listen": "127.0.0.1", "port": decoy, "protocol": "http",
                "settings": {},
                "streamSettings": {"security": "tls", "tlsSettings": {
                    "certificates": [certificate], "alpn": ["h2", "http/1.1"]}},
            }));
            json!({
                "tag": "proxy", "protocol": "vless",
                "settings": {"vnext": [{"address": "127.0.0.1", "port": port, "users": [
                    {"id": uuid, "encryption": "none", "flow": "xtls-rprx-vision"}]}]},
                "streamSettings": {"network": "tcp", "security": "reality", "realitySettings": {
                    "serverName": "cm-test.invalid", "fingerprint": "chrome",
                    "publicKey": public_key, "shortId": "0123abcd"}},
            })
        }
        Protocol::Hysteria2 => {
            let (certificate, pin) = certificate(engine);
            let auth = generate(engine, &["uuid"])[0].clone();
            inbounds.push(json!({
                "tag": "in", "listen": "127.0.0.1", "port": port, "protocol": "hysteria",
                "settings": {"version": 2, "users": [{"auth": auth}]},
                "streamSettings": {"network": "hysteria", "security": "tls",
                    "tlsSettings": {"certificates": [certificate], "alpn": ["h3"]},
                    "hysteriaSettings": {"version": 2}},
            }));
            json!({
                "tag": "proxy", "protocol": "hysteria",
                "settings": {"version": 2, "address": "127.0.0.1", "port": port},
                "streamSettings": {"network": "hysteria", "security": "tls",
                    "tlsSettings": {"serverName": "cm-test.invalid", "pinnedPeerCertSha256": pin,
                        "alpn": ["h3"]},
                    "hysteriaSettings": {"version": 2, "auth": auth}},
            })
        }
        Protocol::Shadowsocks => {
            let mut key = [0u8; 16];
            getrandom::fill(&mut key).unwrap();
            let password = base64::Engine::encode(&base64::engine::general_purpose::STANDARD, key);
            inbounds.push(json!({
                "tag": "in", "listen": "127.0.0.1", "port": port, "protocol": "shadowsocks",
                "settings": {"method": "2022-blake3-aes-128-gcm", "password": password,
                    "network": "tcp,udp"},
            }));
            json!({
                "tag": "proxy", "protocol": "shadowsocks",
                "settings": {"servers": [{"address": "127.0.0.1", "port": port,
                    "method": "2022-blake3-aes-128-gcm", "password": password}]},
            })
        }
        Protocol::Trojan => {
            let (certificate, pin) = certificate(engine);
            let password = generate(engine, &["uuid"])[0].clone();
            inbounds.push(json!({
                "tag": "in", "listen": "127.0.0.1", "port": port, "protocol": "trojan",
                "settings": {"clients": [{"password": password}]},
                "streamSettings": {"network": "tcp", "security": "tls",
                    "tlsSettings": {"certificates": [certificate]}},
            }));
            json!({
                "tag": "proxy", "protocol": "trojan",
                "settings": {"servers": [{"address": "127.0.0.1", "port": port,
                    "password": password}]},
                "streamSettings": {"network": "tcp", "security": "tls",
                    "tlsSettings": {"serverName": "cm-test.invalid", "pinnedPeerCertSha256": pin}},
            })
        }
        Protocol::WireGuard => {
            let (server_private, server_public) = key_pair(engine, "wg");
            let (client_private, client_public) = key_pair(engine, "wg");
            inbounds.push(json!({
                "tag": "in", "listen": "127.0.0.1", "port": port, "protocol": "wireguard",
                "settings": {"secretKey": server_private, "address": ["10.77.0.1/32"],
                    "peers": [{"publicKey": client_public, "allowedIPs": ["10.77.0.2/32"]}]},
            }));
            json!({
                "tag": "proxy", "protocol": "wireguard",
                "settings": {"secretKey": client_private, "address": ["10.77.0.2/32"],
                    "peers": [{"endpoint": format!("127.0.0.1:{port}"),
                        "publicKey": server_public, "allowedIPs": ["0.0.0.0/0"]}],
                    "remoteDNS": [TUNNEL_DNS]},
            })
        }
    };
    (inbounds, client)
}

/// Sends whatever it is given to `port` on this computer.
fn local(tag: &str, port: u16) -> Value {
    json!({"tag": tag, "protocol": "freedom", "settings": {
        "redirect": format!("127.0.0.1:{port}"),
        "finalRules": [{"action": "allow", "ip": ["127.0.0.1/32"]}]}})
}

/// An engine server for `protocol` and the client fragment that reaches it.
pub(super) fn node(engine: &Path, protocol: Protocol, services: &Services) -> (Value, String) {
    let (inbounds, client) = endpoint(engine, protocol);
    let server = serving(inbounds, services);
    (server, json!({"outbounds": [client]}).to_string())
}

/// An engine server that sends what comes in at `inbounds` to `services`.
fn serving(inbounds: Vec<Value>, services: &Services) -> Value {
    json!({
        "log": {"loglevel": "none", "access": "none", "error": "none"},
        "dns": {"hosts": {"trace.cm-test.invalid": SERVICES, "geo.cm-test.invalid": SERVICES}},
        "inbounds": inbounds,
        "outbounds": [
            local("resolver", services.dns),
            local("services", services.http),
            {"tag": "tunnel-dns", "protocol": "dns"},
            {"tag": "nowhere", "protocol": "blackhole"},
        ],
        "routing": {"domainStrategy": "AsIs", "rules": [
            {"type": "field", "ip": [format!("{}/32", PROBE_TARGET.ip())], "outboundTag": "resolver"},
            {"type": "field", "ip": [format!("{TUNNEL_DNS}/32")], "port": "53", "outboundTag": "tunnel-dns"},
            {"type": "field", "ip": [format!("{SERVICES}/32")], "outboundTag": "services"},
            {"type": "field", "domain": ["full:trace.cm-test.invalid", "full:geo.cm-test.invalid"],
                "outboundTag": "services"},
            {"type": "field", "network": "tcp,udp", "outboundTag": "nowhere"},
        ]},
    })
}

/// A VLESS exit over XHTTP that answers over a second connection: its server, which takes only
/// connections that open with a front's PROXY protocol line, the port, and the outbound for it.
pub(super) fn split_exit(engine: &Path, services: &Services) -> (Value, u16, Value) {
    let uuid = generate(engine, &["uuid"])[0].clone();
    let port = free_tcp_port();
    let xhttp = json!({"path": "/split"});
    let server = serving(
        vec![json!({
            "tag": "in", "listen": "127.0.0.1", "port": port, "protocol": "vless",
            "settings": {"clients": [{"id": uuid}], "decryption": "none"},
            "streamSettings": {"network": "xhttp", "xhttpSettings": xhttp,
                "sockopt": {"acceptProxyProtocol": true}},
        })],
        services,
    );
    let client = json!({
        "protocol": "vless",
        "settings": {"address": EXIT_HOST, "port": EXIT_PORT, "id": uuid, "encryption": "none"},
        "streamSettings": {"network": "xhttp", "xhttpSettings": {"path": "/split", "extra": {
            "downloadSettings": {"address": EXIT_HOST, "port": EXIT_PORT, "network": "xhttp",
                "xhttpSettings": xhttp}}}},
    });
    (server, port, client)
}

/// A front node: an engine server for `protocol` that takes connections to the static exit, by
/// its name, and to nothing else, and the outbound that reaches it. It puts a PROXY protocol
/// line ahead of each connection it makes, which tells them from any other.
pub(super) fn front(engine: &Path, protocol: Protocol, exit: u16) -> (Value, Value) {
    let (inbounds, client) = endpoint(engine, protocol);
    let mut to_exit = local("exit", exit);
    to_exit["settings"]["proxyProtocol"] = json!(1);
    let server = json!({
        "log": {"loglevel": "none", "access": "none", "error": "none"},
        "inbounds": inbounds,
        "outbounds": [to_exit, {"tag": "nowhere", "protocol": "blackhole"}],
        "routing": {"domainStrategy": "AsIs", "rules": [
            {"type": "field", "domain": [format!("full:{EXIT_HOST}")],
                "port": EXIT_PORT.to_string(), "network": "tcp", "outboundTag": "exit"},
            {"type": "field", "network": "tcp,udp", "outboundTag": "nowhere"},
        ]},
    });
    (server, client)
}

pub(super) struct Server {
    pub(super) child: tokio::process::Child,
    _dir: tempfile::TempDir,
}

pub(super) async fn start_server(engine: &Path, config: &Value) -> Server {
    let dir = tempfile::TempDir::new().unwrap();
    let mut command = tokio::process::Command::new(engine);
    command
        .args(["run", "-c", "stdin:"])
        .env_clear()
        .current_dir(dir.path())
        .stdin(Stdio::piped())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .kill_on_drop(true);
    let mut child = cm_platform::spawn_child(&mut command).unwrap();
    let mut stdin = child.stdin.take().unwrap();
    stdin
        .write_all(config.to_string().as_bytes())
        .await
        .unwrap();
    drop(stdin);
    tokio::time::sleep(Duration::from_millis(500)).await;
    assert!(child.try_wait().unwrap().is_none(), "the server started");
    Server { child, _dir: dir }
}
