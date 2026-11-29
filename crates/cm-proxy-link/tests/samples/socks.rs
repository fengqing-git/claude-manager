//! SOCKS5 links and bare addresses, dialed natively.

use super::*;

pub fn socks_links() -> Vec<Sample> {
    vec![
        socks(
            "socks5 with credentials",
            "socks5://alice:s3cr%3At@proxy.example.com:1080#Office",
            ("proxy.example.com", 1080),
            Some("Office"),
            Some(("alice", "s3cr:t")),
        ),
        socks(
            "socks5h without credentials",
            "socks5h://10.0.0.1:1080/",
            ("10.0.0.1", 1080),
            None,
            None,
        ),
        socks(
            "socks with base64 credentials",
            "socks://YWxpY2U6d29uZGVyOmxhbmQ=@s.example.com:1080#v2rayN",
            ("s.example.com", 1080),
            Some("v2rayN"),
            Some(("alice", "wonder:land")),
        ),
        socks(
            "bare host and port",
            "proxy.example.com:1080",
            ("proxy.example.com", 1080),
            None,
            None,
        ),
        socks(
            "bare host, port, user and password",
            "198.51.100.9:1080:bob:pa:ss",
            ("198.51.100.9", 1080),
            None,
            Some(("bob", "pa:ss")),
        ),
        socks(
            "bare credentials at host",
            "bob:p@ss@[::1]:1080",
            ("::1", 1080),
            None,
            Some(("bob", "p@ss")),
        ),
        socks(
            "xray socks outbound",
            r#"{"protocol":"socks","tag":"Office SOCKS","settings":{"address":"127.0.0.1",
                "port":1080,"user":"u","pass":"p"}}"#,
            ("127.0.0.1", 1080),
            Some("Office SOCKS"),
            Some(("u", "p")),
        ),
        socks(
            "xray socks outbound in the servers form",
            r#"{"protocol":"socks","settings":{"servers":[{"address":"s.example.com","port":1080,
                "users":[{"user":"u2","pass":"p2"}]}]}}"#,
            ("s.example.com", 1080),
            None,
            Some(("u2", "p2")),
        ),
    ]
}
