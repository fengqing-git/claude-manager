//! A real VLESS REALITY node, read from a file that never enters the repository.
//!
//! Ignored by default; run it with
//! `CM_TEST_NODE_LINK=/path/to/link.txt cargo test -p cm-proxy-link --test real_node -- --ignored`.
//! With `CM_PROXY_CORE=/path/to/xray` it also starts Xray with the parsed fragment and asks
//! https://api.ipify.org through it (this contacts the node and the internet); with
//! `CM_TEST_NODE_EXIT_IP` it checks the answer. Nothing it prints contains the link.

use std::io::{Read as _, Write as _};
use std::net::TcpListener;
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

use cm_model::ProxyProtocol;
use cm_proxy_link::{LinkSecret, parse};
use serde_json::json;

#[test]
#[ignore = "needs a real node: set CM_TEST_NODE_LINK"]
fn reads_and_reaches_the_real_node() {
    let Some(path) = std::env::var_os("CM_TEST_NODE_LINK") else {
        eprintln!("CM_TEST_NODE_LINK is not set: skipping");
        return;
    };
    let mut link = String::new();
    std::fs::File::open(path)
        .and_then(|mut file| file.read_to_string(&mut link))
        .expect("the link file is readable");
    let parsed = parse(&link).unwrap_or_else(|error| panic!("the link is refused: {error}"));
    assert_eq!(parsed.protocol, ProxyProtocol::Vless);
    let detail = parsed.detail.clone().unwrap_or_default();
    assert!(detail.starts_with("REALITY"), "detail: {detail}");
    let authority = cm_model::authority(&parsed.host, parsed.port);
    assert!(
        link.contains(&authority),
        "the node address differs from the link's"
    );
    let LinkSecret::Core(spec) = parsed.secret else {
        panic!("a VLESS node runs in Xray");
    };
    assert!(!cm_proxy_link::is_insecure(&spec));
    let Some(core) = std::env::var_os("CM_PROXY_CORE") else {
        return;
    };
    let exit_ip = fetch_exit_ip(&core, &spec.value()["outbounds"]);
    if let Ok(expected) = std::env::var("CM_TEST_NODE_EXIT_IP") {
        assert!(
            exit_ip == expected,
            "the exit IP differs from CM_TEST_NODE_EXIT_IP"
        );
    }
    eprintln!("reached the internet through the node");
}

#[allow(
    clippy::disallowed_methods,
    reason = "a manual test running Xray and curl, not the daemon"
)]
fn fetch_exit_ip(core: &std::ffi::OsStr, outbounds: &serde_json::Value) -> String {
    let port = TcpListener::bind("127.0.0.1:0")
        .and_then(|listener| listener.local_addr())
        .expect("a free port")
        .port();
    let config = json!({
        "log": { "access": "none", "error": "none", "loglevel": "none", "dnsLog": false },
        "inbounds": [{
            "tag": "gw-in", "listen": "127.0.0.1", "port": port, "protocol": "socks",
            "settings": { "auth": "password", "udp": false, "accounts": [{ "user": "gw", "pass": "real-node-test" }] },
        }],
        "outbounds": outbounds,
    });
    let mut xray = Command::new(core)
        .args(["run", "-c", "stdin:"])
        .env_clear()
        .stdin(Stdio::piped())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .expect("Xray starts");
    let mut stdin = xray.stdin.take().expect("Xray's stdin");
    stdin
        .write_all(config.to_string().as_bytes())
        .expect("the config reaches Xray");
    drop(stdin);
    let deadline = Instant::now() + Duration::from_secs(5);
    while std::net::TcpStream::connect(("127.0.0.1", port)).is_err() {
        assert!(Instant::now() < deadline, "Xray never listened");
        std::thread::sleep(Duration::from_millis(50));
    }
    let output = Command::new("curl")
        .args(["--silent", "--max-time", "20", "--socks5-hostname"])
        .arg(format!("gw:real-node-test@127.0.0.1:{port}"))
        .arg("https://api.ipify.org")
        .output();
    // Only this test's own child, by its handle.
    let _ = xray.kill();
    let _ = xray.wait();
    let output = output.expect("curl runs");
    assert!(output.status.success(), "no answer through the node");
    String::from_utf8_lossy(&output.stdout).trim().to_owned()
}
