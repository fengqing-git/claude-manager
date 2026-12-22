//! Errors and debug output never repeat the passwords, UUIDs and keys they were given.

mod samples;
mod support;

use cm_proxy_link::{CoreSpec, LinkSecret, parse};
use samples::{REALITY_KEY, SS2022_KEY, UUID, WG_PRIVATE};
use support::base64_encode;

/// Errors and debug output must never repeat a password, UUID, key or path from the input.
#[test]
fn errors_never_repeat_secrets() {
    const SECRET: &str = "Zx9Sec7ret";
    let inputs = [
        format!("vless://{SECRET}@v.example.com:443?type=xhttp"),
        format!("vless://{SECRET}@v.example.com:443?security=reality&pbk={SECRET}"),
        format!("vless://{SECRET}@v.example.com:443?security=tls&fp={SECRET}"),
        format!("vless://{SECRET}@v.example.com:443?type={SECRET}"),
        format!("vless://{SECRET}@v.example.com:443?encryption={SECRET}"),
        format!("vless://{SECRET}@v.example.com:443?flow={SECRET}"),
        format!("vless://{SECRET}@{SECRET}_x:443"),
        format!("vless://{SECRET}@v.example.com:{SECRET}"),
        format!("trojan://{SECRET}@t.example.com:443?security={SECRET}"),
        format!("ss://aes-256-gcm:{SECRET}@s.example.com:443?plugin={SECRET}"),
        format!("ss://{SECRET}:{SECRET}@s.example.com:443"),
        format!("ss://2022-blake3-aes-128-gcm:{SECRET}@s.example.com:443"),
        format!("hy2://{SECRET}@h.example.com:443?obfs={SECRET}"),
        format!("hy2://{SECRET}@h.example.com:443?pinSHA256={SECRET}"),
        format!("hy2://{SECRET}@h.example.com:443?upmbps={SECRET}"),
        format!("vless://{SECRET}@v.example.com:443?security=tls&pcs={SECRET}"),
        format!("vless://{SECRET}@v.example.com:443?security=tls&ech={SECRET}%2Bhttps%3A%2F%2Fx"),
        format!("vless://{SECRET}@v.example.com:443?type=xhttp&mode={SECRET}"),
        format!("vless://{SECRET}@v.example.com:443?type=xhttp&extra={SECRET}"),
        format!("vless://{SECRET}@v.example.com:443?type=kcp&headerType={SECRET}"),
        format!("vless://{SECRET}@v.example.com:443?fm={SECRET}"),
        format!("socks5://{SECRET}@s.example.com:1080"),
        format!("{SECRET}:{SECRET}@s.example.com"),
        format!("wireguard://{SECRET}@w.example.com:1?publickey={SECRET}&address=10.0.0.2"),
        format!(
            "[Interface]\nPrivateKey = {SECRET}\nAddress = 10.0.0.2\n[Peer]\nPublicKey = {SECRET}\nEndpoint = w.example.com:1\n"
        ),
        format!(
            r#"{{"protocol":"vless","settings":{{"address":"v.example.com","port":443,"id":"{SECRET}"}},
               "{SECRET}":1}}"#
        ),
        format!(
            r#"{{"protocol":"vless","settings":{{"address":"v.example.com","port":443,"id":"{SECRET}"}},
               "streamSettings":{{"security":"tls","sockopt":{{"dialerProxy":"{SECRET}"}}}}}}"#
        ),
        format!(
            r#"{{"protocol":"socks","tag":"{SECRET}","settings":{{"address":"s.example.com","port":1,
               "user":"{SECRET}","pass":"{SECRET}"}},
               "streamSettings":{{"sockopt":{{"dialerProxy":"{SECRET}x"}}}}}}"#
        ),
        format!(
            r#"{{"outbounds":[{{"protocol":"socks","tag":"a","settings":{{"address":"s.example.com",
               "port":1,"username":"{SECRET}","password":"{SECRET}"}},
               "streamSettings":{{"sockopt":{{"dialerProxy":"{SECRET}"}}}}}},
               {{"protocol":"socks","tag":"{SECRET}","settings":{{"address":"f.example.com","port":1}}}}]}}"#
        ),
        format!(r#"{{"protocol":"{SECRET}","settings":{{"password":"{SECRET}"}}}}"#),
        format!(
            r#"{{"protocol":"vless","settings":{{"address":"v.example.com","port":"{SECRET}"}}}}"#
        ),
        format!(r#"{{"protocol":"vless","settings":{{"address":"{SECRET}_x","port":1}}}}"#),
        format!(r#"{{"protocol":"vless","settings":{{"address":"env:{SECRET}","port":1}}}}"#),
        format!(
            r#"{{"protocol":"vless","settings":{{"address":"v.example.com","port":443,"id":{SECRET}}}}}"#
        ),
        format!(r#"{{"outbounds":[],"{SECRET}":[]}}"#),
        format!(
            r#"{{"protocol":"socks","settings":{{"address":"s.example.com","port":1,"user":"u","pass":"p","{SECRET}":1}}}}"#
        ),
        format!(
            r#"{{"protocol":"wireguard","settings":{{"secretKey":"{SECRET}","peers":[{{"endpoint":"w.example.com:1"}}]}}}}"#
        ),
        format!(
            "vmess://{}",
            base64_encode(&format!(
                r#"{{"add":"{SECRET}_","port":"1","id":"{SECRET}","net":"{SECRET}"}}"#
            ))
        ),
        format!(
            "vmess://{}",
            base64_encode(&format!(
                r#"{{"add":"v.example.com","port":"1","id":"{SECRET}","scy":"{SECRET}"}}"#
            ))
        ),
    ];
    let lowered = SECRET.to_ascii_lowercase();
    for input in inputs {
        let error = parse(&input).expect_err(&input);
        for text in [error.to_string(), format!("{error:?}")] {
            assert!(
                !text.contains(SECRET) && !text.to_ascii_lowercase().contains(&lowered),
                "{input} -> {text}"
            );
        }
    }
    for json in [
        format!(
            r#"{{"outbounds":[{{"protocol":"trojan","tag":"proxy","settings":{{"password":{SECRET}}}}}]}}"#
        ),
        format!(
            r#"{{"outbounds":[{{"protocol":"trojan","tag":"{SECRET}","settings":{{"address":"t.example.com","port":1}}}}]}}"#
        ),
        format!(
            r#"{{"outbounds":[{{"protocol":"trojan","tag":"proxy","settings":{{"address":"t.example.com","port":1}},"{SECRET}_File":"x"}}]}}"#
        ),
    ] {
        let error = CoreSpec::from_json(&json).unwrap_err();
        assert!(!format!("{error} {error:?}").contains(SECRET), "{json}");
    }
}

#[test]
fn parsed_links_never_show_their_secrets_in_debug_output() {
    for sample in samples::all() {
        let parsed = parse(&sample.input).unwrap();
        let debug = format!("{parsed:?}");
        for secret in [
            UUID,
            REALITY_KEY,
            SS2022_KEY,
            WG_PRIVATE,
            "Pa55-w0rd!",
            "S3cret@pass",
            "obfs-secret",
            "s3cr:t",
        ] {
            assert!(!debug.contains(secret), "{}: {debug}", sample.case);
        }
        if let LinkSecret::Core(spec) = &parsed.secret {
            assert_eq!(format!("{spec:?}"), "CoreSpec(<redacted>)");
        }
    }
}
