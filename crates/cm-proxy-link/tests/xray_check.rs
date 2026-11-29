//! Xray-core itself accepts every fragment the parser produces.
//!
//! Runs only when `CM_PROXY_CORE` names an Xray-core binary (v26.11.9 or later):
//! `CM_PROXY_CORE=/path/to/xray cargo test -p cm-proxy-link --test xray_check`.
//! Each sample becomes the config the daemon runs (a password-protected SOCKS inbound on
//! loopback, the fragment, whose first outbound takes all traffic) and goes through
//! `xray run -test -c stdin:`, which builds every outbound without contacting anything.

mod samples;

use std::io::Write as _;
use std::process::{Command, Stdio};

use cm_proxy_link::{CoreSpec, LinkSecret, parse};
use serde_json::{Value, json};

fn full_config(spec: &CoreSpec) -> Value {
    json!({
        "log": { "loglevel": "none" },
        "inbounds": [{
            "tag": "gw-in", "listen": "127.0.0.1", "port": 21080, "protocol": "socks",
            "settings": {
                "auth": "password", "udp": true,
                "accounts": [{ "user": "gw", "pass": "per-launch-secret" }],
            },
        }],
        "outbounds": spec.value()["outbounds"].clone(),
    })
}

#[allow(
    clippy::disallowed_methods,
    reason = "a test running the engine's config check, not the daemon"
)]
fn check(binary: &std::ffi::OsStr, config: &Value) -> Result<(), String> {
    let mut child = Command::new(binary)
        .args(["run", "-test", "-c", "stdin:"])
        .env_clear()
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .map_err(|error| error.to_string())?;
    let mut stdin = child.stdin.take().ok_or("no stdin")?;
    stdin
        .write_all(config.to_string().as_bytes())
        .map_err(|error| error.to_string())?;
    drop(stdin);
    let output = child
        .wait_with_output()
        .map_err(|error| error.to_string())?;
    if output.status.success() {
        Ok(())
    } else {
        let mut text = String::from_utf8_lossy(&output.stdout).into_owned();
        text.push_str(&String::from_utf8_lossy(&output.stderr));
        Err(text)
    }
}

#[test]
fn xray_accepts_every_generated_fragment() {
    let Some(binary) = std::env::var_os("CM_PROXY_CORE") else {
        eprintln!("CM_PROXY_CORE is not set: skipping the Xray check");
        return;
    };
    let mut checked = 0;
    let mut failures = Vec::new();
    for sample in samples::all() {
        let parsed =
            parse(&sample.input).unwrap_or_else(|error| panic!("{}: {error}", sample.case));
        let LinkSecret::Core(spec) = parsed.secret else {
            continue;
        };
        checked += 1;
        if let Err(error) = check(&binary, &full_config(&spec)) {
            let reason = error.lines().last().unwrap_or_default().to_owned();
            failures.push(format!("{}: {reason}", sample.case));
        }
    }
    assert!(
        failures.is_empty(),
        "Xray refused:\n{}",
        failures.join("\n")
    );
    eprintln!("Xray accepted {checked} fragments");
    assert!(checked >= 30, "only {checked} fragments checked");
}

#[test]
fn xray_refuses_a_broken_fragment() {
    let Some(binary) = std::env::var_os("CM_PROXY_CORE") else {
        return;
    };
    let config = json!({
        "outbounds": [{
            "protocol": "vless", "tag": "proxy",
            "settings": { "address": "v.example.com", "port": 443, "id": "x", "encryption": "bogus" },
        }],
    });
    assert!(check(&binary, &config).is_err());
}
