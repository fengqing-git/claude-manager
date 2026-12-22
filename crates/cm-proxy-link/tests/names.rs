//! A setting is the same setting in every spelling Xray takes for its name, wherever the
//! fragment holding it came from: pasted JSON, the JSON inside a share link, or storage.

mod samples;
mod support;

use cm_proxy_link::{ChainProblem, CoreSpec, LinkError, LinkSecret, parse};
use samples::UUID;
use serde_json::{Value, json};
use support::{base64_encode, forbidden, percent_encode, respell, spellings, unsupported};

/// Everything refused in any stream settings, with its error.
fn refused_streams() -> Vec<(LinkError, Value)> {
    let tls = |settings: Value| json!({ "tlsSettings": settings });
    let sockopt = |settings: Value| json!({ "sockopt": settings });
    let mask = |mask: Value| json!({ "finalmask": { "udp": [mask] } });
    let ports =
        |ports: &str| mask(json!({ "type": "udphop", "settings": { "remotePorts": ports } }));
    let settings = [
        ("interface", sockopt(json!({ "interface": "en0" }))),
        ("mark", sockopt(json!({ "mark": 255 }))),
        ("tproxy", sockopt(json!({ "tproxy": "redirect" }))),
        ("customSockopt", sockopt(json!({ "customSockopt": [] }))),
        (
            "domainStrategy",
            sockopt(json!({ "domainStrategy": "UseIP" })),
        ),
        (
            "addressPortStrategy",
            sockopt(json!({ "addressPortStrategy": "SrvPortOnly" })),
        ),
        ("masterKeyLog", tls(json!({ "masterKeyLog": "keys" }))),
        (
            "masterKeyLog",
            json!({ "realitySettings": { "masterKeyLog": "keys" } }),
        ),
        ("echSockopt", tls(json!({ "echSockopt": {} }))),
        (
            "echConfigList",
            tls(json!({ "echConfigList": "a.example+https://192.0.2.1/dns-query" })),
        ),
        (
            "certificateFile",
            tls(json!({ "certificates": [{ "certificateFile": "ca.pem" }] })),
        ),
        (
            "keyFile",
            tls(json!({ "certificates": [{ "keyFile": "key.pem" }] })),
        ),
        ("an unknown field", tls(json!({ "caFile": "ca.pem" }))),
        ("reverse", json!({ "reverse": { "tag": "r" } })),
        ("xdriveSettings", json!({ "xdriveSettings": {} })),
        ("masqueSettings", json!({ "masqueSettings": {} })),
        (
            "script",
            mask(json!({ "type": "noise", "settings": { "script": "noise.lua" } })),
        ),
        (
            "mark",
            mask(json!({ "type": "header-custom", "settings": { "clients": [[{ "mark": 1 }]] } })),
        ),
    ];
    let values = [
        (LinkError::Mask("realm"), mask(json!({ "type": "realm" }))),
        (LinkError::Mask("xdns"), mask(json!({ "type": "XDNS" }))),
        (
            LinkError::Mask("xicmp"),
            mask(json!({ "type": "x\u{130}cmp" })),
        ),
        (LinkError::Environment("remotePorts"), ports("env:PORTS")),
        (
            LinkError::Environment("remotePorts"),
            ports("443, env:PORTS"),
        ),
    ];
    settings
        .into_iter()
        .map(|(name, stream)| (forbidden(name), stream))
        .chain(values)
        .collect()
}

fn outbound(stream: &Value) -> Value {
    let mut made = json!({
        "protocol": "vless",
        "tag": "proxy",
        "settings": { "address": "n.example.com", "port": 443, "id": UUID, "encryption": "none" },
        "streamSettings": { "network": "xhttp", "security": "tls" },
    });
    merge(&mut made["streamSettings"], stream);
    made
}

fn merge(object: &mut Value, more: &Value) {
    for (name, value) in more.as_object().into_iter().flatten() {
        object[name] = value.clone();
    }
}

/// XHTTP's `extra` with `stream` in the settings of its download connection.
fn extra(stream: &Value) -> Value {
    let mut download =
        json!({ "address": "d.example.com", "port": 443, "network": "xhttp", "security": "tls" });
    merge(&mut download, stream);
    json!({ "downloadSettings": download })
}

fn assert_refused(input: &str, expected: &LinkError) {
    match parse(input) {
        Ok(_) => panic!("accepted {input}"),
        Err(error) => assert_eq!(&error, expected, "{input}"),
    }
}

#[test]
fn refused_settings_are_refused_in_every_spelling() {
    for (expected, stream) in refused_streams() {
        for json in spellings(&outbound(&stream)) {
            assert_refused(&json.to_string(), &expected);
            let stored = json!({ "outbounds": [json] }).to_string();
            assert_eq!(
                CoreSpec::from_json(&stored),
                Err(expected.clone()),
                "{stored}"
            );
        }
    }
    for name in ["address", "port", "method"] {
        for json in spellings(&outbound(&json!({ name: "x" }))) {
            assert_refused(&json.to_string(), &forbidden(name));
        }
    }
}

#[test]
fn the_download_half_of_a_connection_is_checked_like_the_rest() {
    let mut streams = refused_streams();
    streams.push((
        forbidden("dialerProxy"),
        json!({ "sockopt": { "dialerProxy": "proxy" } }),
    ));
    streams.push((
        LinkError::Environment("address"),
        json!({ "address": "env:HOST" }),
    ));
    for (name, value) in [
        ("network", "xdrive"),
        ("method", "masque"),
        ("security", "xtls"),
    ] {
        streams.push((
            unsupported(&format!("downloadSettings.{name}")),
            json!({ name: value }),
        ));
    }
    for (expected, stream) in streams {
        let extra = extra(&stream);
        // Xray reads them in `extra` and beside it, under the transport's old name too.
        let mut beside = json!({ "path": "/" });
        merge(&mut beside, &extra);
        for settings in [json!({ "path": "/", "extra": extra }), beside] {
            for name in ["xhttpSettings", "splithttpSettings"] {
                for json in spellings(&outbound(&json!({ name: settings }))) {
                    assert_refused(&json.to_string(), &expected);
                }
            }
        }
        for extra in spellings(&extra) {
            let extra = extra.to_string();
            let query = percent_encode(&extra);
            assert_refused(
                &format!("vless://{UUID}@n.example.com:443?security=tls&type=xhttp&extra={query}"),
                &expected,
            );
            assert_refused(
                &format!("trojan://pw@n.example.com:443?type=xhttp&extra={query}"),
                &expected,
            );
            let fields = json!({
                "add": "n.example.com", "port": "443", "id": UUID, "net": "xhttp", "tls": "tls",
                "extra": extra,
            });
            assert_refused(
                &format!("vmess://{}", base64_encode(&fields.to_string())),
                &expected,
            );
        }
    }
}

#[test]
fn masks_of_a_link_are_checked_in_every_spelling() {
    for (expected, stream) in refused_streams() {
        let Some(mask) = stream.get("finalmask") else {
            continue;
        };
        for mask in spellings(mask) {
            let query = percent_encode(&mask.to_string());
            assert_refused(
                &format!("vless://{UUID}@n.example.com:443?security=tls&fm={query}"),
                &expected,
            );
        }
    }
}

#[test]
fn an_accepted_fragment_means_the_same_in_every_spelling() {
    let folded = |spec: &CoreSpec| {
        respell(&spec.value(), &|name| {
            name.replace('\u{17f}', "s")
                .replace('\u{212a}', "k")
                .to_ascii_lowercase()
        })
    };
    for sample in samples::all() {
        let case = sample.case;
        let parsed = parse(&sample.input).unwrap();
        let LinkSecret::Core(spec) = parsed.secret else {
            continue;
        };
        for json in spellings(&spec.value()) {
            let read = CoreSpec::from_json(&json.to_string())
                .unwrap_or_else(|error| panic!("{case}: {error}: {json}"));
            assert_eq!(read.summary(), spec.summary(), "{case}");
            assert_eq!(read.dns_servers(), spec.dns_servers(), "{case}");
            assert_eq!(folded(&read), folded(&spec), "{case}");
        }
    }
}

#[test]
fn pasted_json_is_read_in_every_spelling() {
    let socks = json!({
        "protocol": "socks",
        "tag": "home",
        "settings": { "servers": [{
            "address": "s.example.com", "port": 1080, "users": [{ "user": "u", "pass": "p" }],
        }] },
    });
    let inputs = samples::pasted_json()
        .into_iter()
        .map(|sample| sample.input.trim().trim_end_matches(',').to_owned())
        .chain([socks.to_string()]);
    for input in inputs {
        let expected = parse(&input).unwrap();
        for json in spellings(&serde_json::from_str(&input).unwrap()) {
            let read = parse(&json.to_string()).unwrap_or_else(|error| panic!("{error}: {json}"));
            assert_eq!(read.protocol, expected.protocol, "{json}");
            assert_eq!(read.host, expected.host, "{json}");
            assert_eq!(read.port, expected.port, "{json}");
            assert_eq!(read.detail, expected.detail, "{json}");
            assert_eq!(read.name, expected.name, "{json}");
        }
    }
}

#[test]
fn a_fragment_in_xrays_spelling_is_stored_as_it_is() {
    let json = format!(
        r#"{{"outbounds":[{{"protocol":"vless","settings":{{"address":"n.example.com","encryption":"none","id":"{UUID}","port":443}},"streamSettings":{{"network":"ws","security":"tls","sockopt":{{"V6Only":true,"tcpNoDelay":true}},"tlsSettings":{{"fingerprint":"chrome","serverName":"n.example.com","備註":"東京"}},"wsSettings":{{"headers":{{"HOST":"a","X-Port":"1"}},"path":"/"}}}},"tag":"proxy"}}]}}"#
    );
    let spec = CoreSpec::from_json(&json).unwrap();
    assert_eq!(spec.as_json(), json);
}

#[test]
fn a_setting_given_twice_is_refused_by_name() {
    let repeated = |name: &str| LinkError::Repeated(name.to_owned());
    let vless = |settings: &str, stream: &str| {
        format!(
            r#"{{"protocol":"vless","tag":"proxy","settings":{{"address":"n.example.com","port":443,
               "id":"{UUID}","encryption":"none"{settings}}},
               "streamSettings":{{"network":"raw","security":"tls"{stream}}}}}"#
        )
    };
    for (json, expected) in [
        (
            vless(r#","Address":"other.example.com""#, ""),
            repeated("address"),
        ),
        (vless("", r#","ſecurity":"none""#), repeated("security")),
        (
            vless("", r#","tlsSettings":{"hunter2":1,"Hunter2":2}"#),
            repeated("an unknown field"),
        ),
    ] {
        assert_refused(&json, &expected);
        let stored = format!(r#"{{"outbounds":[{json}]}}"#);
        assert_eq!(CoreSpec::from_json(&stored), Err(expected), "{json}");
    }
}

#[test]
fn an_error_tells_a_refused_setting_from_other_problems() {
    for (error, setting) in [
        (forbidden("domainStrategy"), Some("domainStrategy")),
        (forbidden("protocol freedom"), None),
        (forbidden("an unknown field"), None),
        (LinkError::Environment("address"), None),
        (LinkError::Mask("realm"), None),
        (LinkError::Repeated("address".into()), None),
        (LinkError::Invalid("pbk"), None),
        (LinkError::Chain(ChainProblem::MissingFront), None),
        (LinkError::Malformed, None),
    ] {
        assert_eq!(error.forbidden_setting(), setting);
    }
}
