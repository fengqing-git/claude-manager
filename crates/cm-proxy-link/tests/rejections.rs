//! Links refused, each with its reason: schemes and options Xray lacks, broken addresses, keys
//! and credentials.

mod samples;
mod support;

use cm_proxy_link::{LinkError, MAX_INPUT};
use samples::{REALITY_KEY, UUID, WG_PRIVATE, WG_PUBLIC};
use support::{assert_refused, base64_encode, encode, unsupported};

fn vless(query: &str) -> String {
    format!("vless://{UUID}@v.example.com:443?security=tls&{query}")
}

fn reality(query: &str) -> String {
    format!("vless://{UUID}@v.example.com:443?security=reality&{query}")
}

fn scheme(name: &str) -> LinkError {
    LinkError::UnsupportedScheme(name.to_owned())
}

#[test]
fn refuses_empty_oversized_and_unknown_input() {
    assert_refused(&[
        (String::new(), LinkError::Empty),
        (" \n\t ".into(), LinkError::Empty),
        ("x".repeat(MAX_INPUT + 1), LinkError::TooLong),
        ("not a proxy".into(), LinkError::Malformed),
        ("just-a-host".into(), LinkError::Malformed),
        ("1http://a.com:1".into(), LinkError::Malformed),
        ("ftp://files.example.com:21".into(), scheme("ftp")),
        ("socks4://1.2.3.4:1080".into(), scheme("socks4")),
        ("socks4a://1.2.3.4:1080".into(), scheme("socks4a")),
        (
            "naive+https://u:p@n.example.com:443".into(),
            scheme("naive+https"),
        ),
        (
            "hysteria://h.example.com:443?auth=a".into(),
            scheme("hysteria"),
        ),
        (
            format!("tuic://{UUID}:pw@t.example.com:443"),
            scheme("tuic"),
        ),
        ("anytls://pw@a.example.com:443".into(), scheme("anytls")),
    ]);
}

#[test]
fn refuses_transports_and_security_xray_lacks() {
    assert_refused(&[
        (vless("type=h2"), unsupported("h2")),
        (vless("type=http"), unsupported("h2")),
        (vless("type=quic"), unsupported("quic")),
        (vless("type=carrier-pigeon"), unsupported("type")),
        (vless("type=tcp&headerType=srtp"), unsupported("headerType")),
        (
            vless("type=kcp&headerType=morse"),
            unsupported("headerType"),
        ),
        (vless("type=grpc&mode=triple"), unsupported("mode")),
        (vless("type=xhttp&mode=fast"), unsupported("mode")),
        (
            vless("type=xhttp&extra=%5B%5D"),
            LinkError::Invalid("extra"),
        ),
        (vless("fm=%5B%5D"), LinkError::Invalid("fm")),
        (
            format!("vless://{UUID}@v.example.com:443?security=xtls"),
            unsupported("security"),
        ),
        (
            reality(&format!("pbk={REALITY_KEY}&type=ws")),
            unsupported("security"),
        ),
        (vless("fp=netscape"), unsupported("fp")),
        (vless("allowInsecure=1"), unsupported("allowInsecure")),
        (vless("insecure=true"), unsupported("allowInsecure")),
        (vless("pcs=zz"), LinkError::Invalid("pcs")),
        (
            vless("ech=dns.google%2Bhttps%3A%2F%2Fdns.google%2Fdns-query"),
            unsupported("ech"),
        ),
        (vless("ech=%21%21"), LinkError::Invalid("ech")),
        (reality("sni=a.com"), LinkError::Missing("pbk")),
        (reality("pbk=short"), LinkError::Invalid("pbk")),
        (
            reality(&format!("pbk={REALITY_KEY}&sid=xyz")),
            LinkError::Invalid("sid"),
        ),
        (
            reality(&format!("pbk={REALITY_KEY}&spx=crawl")),
            LinkError::Invalid("spx"),
        ),
        (
            reality(&format!("pbk={REALITY_KEY}&pqv=c2hvcnQ")),
            LinkError::Invalid("pqv"),
        ),
        // A real ML-DSA-65 key is 2,603 characters: more than a stored fragment may hold.
        (
            reality(&format!("pbk={REALITY_KEY}&pqv={}", "A".repeat(2603))),
            LinkError::TooLong,
        ),
    ]);
}

#[test]
fn refuses_vless_options_xray_lacks() {
    let plain = |host: &str| format!("vless://{UUID}@{host}:443?type=tcp");
    assert_refused(&[
        (vless("encryption=aes-128-gcm"), unsupported("encryption")),
        (
            vless("encryption=mlkem768x25519plus.native.2rtt.abc"),
            unsupported("encryption"),
        ),
        (vless("flow=xtls-rprx-direct"), unsupported("flow")),
        // Xray refuses VLESS and Trojan in the clear unless the server is private.
        (plain("v.example.com"), unsupported("security=none")),
        (plain("8.8.8.8"), unsupported("security=none")),
        (plain("[2001:db8::7]"), unsupported("security=none")),
        (
            "trojan://pw@t.example.com:443?security=none".into(),
            unsupported("security=none"),
        ),
        (format!("vless://{UUID}@v.example.com"), LinkError::Port),
        (format!("vless://{UUID}@v.example.com:0"), LinkError::Port),
        (format!("vless://{UUID}@bad_host:443"), LinkError::Host),
        (
            "vless://@v.example.com:443".into(),
            LinkError::Missing("uuid"),
        ),
        (
            format!("vless://{}@v.example.com:443", "u".repeat(31)),
            LinkError::Invalid("uuid"),
        ),
    ]);
}

#[test]
fn refuses_unsupported_trojan_vmess_and_shadowsocks_options() {
    let vmess = |fields: &str| {
        let json = format!(r#"{{"add":"m.example.com","port":"443","id":"{UUID}",{fields}}}"#);
        format!("vmess://{}", base64_encode(&json))
    };
    let ss = |credentials: &str, query: &str| {
        format!(
            "ss://{}@s.example.com:8388{query}",
            base64_encode(credentials)
        )
    };
    assert_refused(&[
        (
            "trojan://pw@t.example.com:443?type=ws&encryption=ss%3Baes-128-gcm%3Bpw2".into(),
            unsupported("encryption"),
        ),
        (
            "trojan://pw@t.example.com:443?flow=xtls-rprx-direct".into(),
            unsupported("flow"),
        ),
        (
            "trojan://pw@t.example.com:443?sni=t.example.com&allowInsecure=1".into(),
            unsupported("allowInsecure"),
        ),
        (vmess(r#""net":"h2""#), unsupported("h2")),
        (vmess(r#""net":"quic""#), unsupported("quic")),
        (vmess(r#""tls":"reality""#), unsupported("tls")),
        (vmess(r#""scy":"aes-256-cfb""#), unsupported("scy")),
        (
            vmess(r#""tls":"tls","insecure":"1""#),
            unsupported("allowInsecure"),
        ),
        (
            vmess(r#""tls":"tls","pcs":"ab12""#),
            LinkError::Invalid("pcs"),
        ),
        ("vmess://bm90IGpzb24".into(), LinkError::Malformed),
        ("vmess://%%%".into(), LinkError::Malformed),
        (ss("rc4-md5:pw", ""), unsupported("method")),
        (ss("aes-256-cfb:pw", ""), unsupported("method")),
        (ss("none:", ""), unsupported("method")),
        (ss("aes-256-gcm:", ""), LinkError::Missing("password")),
        (
            "ss://2022-blake3-aes-256-gcm:c2hvcnQ%3D@s.example.com:443".into(),
            LinkError::Invalid("password"),
        ),
        (
            ss(
                "aes-256-gcm:pw",
                "?plugin=obfs-local%3Bobfs%3Dhttp%3Bobfs-host%3Da.com",
            ),
            unsupported("plugin"),
        ),
        (
            ss(
                "aes-256-gcm:pw",
                "/?plugin=v2ray-plugin%3Bmode%3Dwebsocket%3Btls",
            ),
            unsupported("plugin"),
        ),
        ("ss://bm90LWEtbGluaw".into(), LinkError::Malformed),
    ]);
}

#[test]
fn refuses_unsupported_hysteria_options() {
    assert_refused(&[
        (
            "hy2://pw@h.example.com:443?obfs=xor".into(),
            unsupported("obfs"),
        ),
        (
            "hy2://pw@h.example.com:443?obfs=salamander".into(),
            LinkError::Missing("obfs-password"),
        ),
        (
            "hy2://pw@h.example.com:443?insecure=1".into(),
            unsupported("allowInsecure"),
        ),
        (
            "hy2://pw@h.example.com:443?pinSHA256=abcd".into(),
            LinkError::Invalid("pcs"),
        ),
        ("hy2://pw@h.example.com:30000-20000".into(), LinkError::Port),
        (
            "hy2://pw@h.example.com:443?mport=1-x".into(),
            LinkError::Port,
        ),
        (
            "hy2://pw@h.example.com:443?upmbps=fast".into(),
            LinkError::Invalid("upmbps"),
        ),
    ]);
}

#[test]
fn refuses_broken_socks_and_wireguard_input() {
    let long = "u".repeat(256);
    let public = encode(WG_PUBLIC);
    assert_refused(&[
        (
            "socks5://alice@s.example.com:1080".into(),
            LinkError::Credentials,
        ),
        (
            format!("socks5://{long}:pw@s.example.com:1080"),
            LinkError::Credentials,
        ),
        ("socks5://s.example.com".into(), LinkError::Port),
        ("s.example.com:99999".into(), LinkError::Malformed),
        ("a b:1080".into(), LinkError::Malformed),
        (
            format!("wireguard://{WG_PRIVATE}@w.example.com:51820?address=10.0.0.2"),
            LinkError::Missing("public key"),
        ),
        (
            format!("wireguard://{WG_PRIVATE}@w.example.com:51820?publickey=abc&address=10.0.0.2"),
            LinkError::Invalid("public key"),
        ),
        (
            format!("wireguard://{WG_PRIVATE}@w.example.com:51820?publickey={public}"),
            LinkError::Missing("address"),
        ),
        (
            format!(
                "wireguard://{WG_PRIVATE}@w.example.com:51820?publickey={public}&address=10.0.0.2\
                 &reserved=1,2"
            ),
            LinkError::Invalid("reserved"),
        ),
        (
            format!("[Interface]\nPrivateKey = {WG_PRIVATE}\nAddress = 10.0.0.2/32\n"),
            LinkError::Missing("peer"),
        ),
        (
            format!(
                "[Interface]\nPrivateKey = {WG_PRIVATE}\nAddress = 10.0.0.2/33\n[Peer]\n\
                 PublicKey = {WG_PUBLIC}\nEndpoint = w.example.com:51820\n"
            ),
            LinkError::Invalid("address"),
        ),
    ]);
}
