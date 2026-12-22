//! The exit IP check through a local SOCKS5 proxy (`cm_instance::testing::MockSocks`) and a
//! plain-HTTP address service it answers itself; nothing leaves the Mac.
#![allow(clippy::unwrap_used)]

use std::net::Ipv4Addr;

use cm_instance::testing::{MockSocks, SocksReply};
use cm_instance::{
    ConnectError, ExitIpError, ExitIpService, ExitIpSource, LookupError, check_claude_exit_with,
    check_exit_ip_with,
};
use url::Url;

const CLAUDE: &str = "claude.cm-test.invalid";
const CLAUDE_ADDRESS: Ipv4Addr = Ipv4Addr::new(192, 0, 2, 44);

fn service() -> ExitIpService {
    ExitIpService {
        claude_url: Url::parse(&format!("http://{CLAUDE}/cdn-cgi/trace")).unwrap(),
        trace_url: Url::parse("http://trace.cm-test.invalid/cdn-cgi/trace").unwrap(),
        fallback_url: Url::parse("http://ip.cm-test.invalid/").unwrap(),
        second_fallback_url: Url::parse("http://checkip.cm-test.invalid/").unwrap(),
    }
}

#[tokio::test]
async fn asks_the_service_through_the_proxy_by_name() {
    let socks = MockSocks::with_credentials("user", "pass word").await;
    socks.reply(
        "trace.cm-test.invalid",
        80,
        SocksReply::Http("fl=1\nip=203.0.113.7\nloc=JP\n".into()),
    );
    let found = check_exit_ip_with(&socks.proxy(), &service())
        .await
        .unwrap();
    assert_eq!(found.ip.to_string(), "203.0.113.7");
    assert_eq!(found.country.as_deref(), Some("JP"));
    assert_eq!(found.source, ExitIpSource::CloudflareTrace);
    let connects = socks.connects();
    assert!(!connects.is_empty());
    assert!(
        connects
            .iter()
            .all(|connect| connect.is_domain && connect.host == "trace.cm-test.invalid"),
        "{connects:?}"
    );
}

#[tokio::test]
async fn falls_back_when_the_trace_fails() {
    let socks = MockSocks::start().await;
    socks.reply(
        "ip.cm-test.invalid",
        80,
        SocksReply::Http("198.51.100.4\n".into()),
    );
    // An answer without an address, and no answer at all, both move on.
    for trace in [SocksReply::Http("no address here".into()), SocksReply::Echo] {
        socks.reply("trace.cm-test.invalid", 80, trace);
        let found = check_exit_ip_with(&socks.proxy(), &service())
            .await
            .unwrap();
        assert_eq!(found.ip.to_string(), "198.51.100.4");
        assert_eq!(found.country, None);
        assert_eq!(found.source, ExitIpSource::Ipify);
    }
}

#[tokio::test]
async fn the_third_provider_answers_when_the_others_fail() {
    let socks = MockSocks::start().await;
    socks.reply("trace.cm-test.invalid", 80, SocksReply::Echo);
    socks.reply(
        "ip.cm-test.invalid",
        80,
        SocksReply::Http("<html>maintenance</html>".into()),
    );
    socks.reply(
        "checkip.cm-test.invalid",
        80,
        SocksReply::Http("203.0.113.9\n".into()),
    );
    let found = check_exit_ip_with(&socks.proxy(), &service())
        .await
        .unwrap();
    assert_eq!(found.ip.to_string(), "203.0.113.9");
    assert_eq!(found.country, None);
    assert_eq!(found.source, ExitIpSource::AmazonCheckIp);
    assert!(
        socks
            .connects()
            .iter()
            .any(|connect| connect.is_domain && connect.host == "checkip.cm-test.invalid")
    );
}

#[tokio::test]
async fn every_service_failing_is_not_a_proxy_failure() {
    let socks = MockSocks::start().await;
    // The proxy connects to the trace service, which answers nonsense; it refuses
    // the second service; the third answers something that is not an address.
    socks.reply(
        "trace.cm-test.invalid",
        80,
        SocksReply::Http("fl=1\n".into()),
    );
    socks.reply(
        "checkip.cm-test.invalid",
        80,
        SocksReply::Http("not an address".into()),
    );
    let error = check_exit_ip_with(&socks.proxy(), &service())
        .await
        .unwrap_err();
    let ExitIpError::ServiceUnavailable(failures) = &error else {
        panic!("{error:?}");
    };
    let sources: Vec<ExitIpSource> = failures.0.iter().map(|(source, _)| *source).collect();
    assert_eq!(
        sources,
        [
            ExitIpSource::CloudflareTrace,
            ExitIpSource::Ipify,
            ExitIpSource::AmazonCheckIp
        ]
    );
    assert!(matches!(failures.0[0].1, ExitIpError::NoAddress));
    assert!(matches!(failures.0[1].1, ExitIpError::Request(_)));
    assert!(matches!(failures.0[2].1, ExitIpError::InvalidAddress(_)));
    let text = failures.to_string();
    assert!(
        text.starts_with("Cloudflare trace: the answer holds no address; ipify: "),
        "{text}"
    );
}

#[tokio::test]
async fn proxy_failures_are_told_apart() {
    let socks = MockSocks::with_credentials("user", "right").await;
    let mut wrong = socks.proxy();
    if let Some(auth) = wrong.auth.as_mut() {
        auth.password = "wrong".to_owned().into();
    }
    let refused = check_exit_ip_with(&wrong, &service()).await.unwrap_err();
    assert!(
        matches!(refused, ExitIpError::Proxy(ConnectError::AuthRejected)),
        "{refused:?}"
    );
    assert_eq!(socks.auth_failures(), 1);

    socks.reply("trace.cm-test.invalid", 80, SocksReply::Refuse(0x02));
    let refused = check_exit_ip_with(&socks.proxy(), &service())
        .await
        .unwrap_err();
    assert!(
        matches!(refused, ExitIpError::Proxy(ConnectError::Reply(_))),
        "{refused:?}"
    );

    let address = socks.address();
    drop(socks);
    // Give the listener a moment to close.
    tokio::task::yield_now().await;
    let gone = cm_instance::ProxyConfig {
        host: address.ip().to_string(),
        port: address.port(),
        auth: None,
    };
    let refused = check_exit_ip_with(&gone, &service()).await.unwrap_err();
    assert!(matches!(refused, ExitIpError::Proxy(_)), "{refused:?}");
}

#[tokio::test]
async fn failed_requests_never_show_the_proxy_password() {
    let socks = MockSocks::with_credentials("user", "hunter2-secret").await;
    // Every service answers with garbage: the requests themselves fail, inside reqwest.
    socks.reply("trace.cm-test.invalid", 80, SocksReply::Echo);
    socks.reply("ip.cm-test.invalid", 80, SocksReply::Echo);
    let error = check_exit_ip_with(&socks.proxy(), &service())
        .await
        .unwrap_err();
    assert!(
        matches!(error, ExitIpError::ServiceUnavailable(_)),
        "{error:?}"
    );
    let mut text = format!("{error:?} {error}");
    let mut source = std::error::Error::source(&error);
    while let Some(cause) = source {
        text.push_str(&format!(" {cause} {cause:?}"));
        source = cause.source();
    }
    assert!(!text.contains("hunter2-secret"), "{text}");
}

/// Claude's site, which only accounts' resolvers know, answers `reply`.
async fn claude(reply: SocksReply) -> MockSocks {
    let socks = MockSocks::with_credentials("user", "pass word").await;
    socks.reply("8.8.8.8", 53, SocksReply::Dns(CLAUDE_ADDRESS));
    socks.reply(&CLAUDE_ADDRESS.to_string(), 80, reply);
    socks
}

#[tokio::test]
async fn claudes_site_is_reached_the_way_an_account_reaches_it() {
    let socks = claude(SocksReply::Http(
        "fl=1\nh=claude.ai\nip=198.51.100.9\nloc=US\n".into(),
    ))
    .await;
    let found = check_claude_exit_with(&socks.proxy(), &service())
        .await
        .unwrap();
    assert_eq!(found.ip.to_string(), "198.51.100.9");
    assert_eq!(found.country.as_deref(), Some("US"));
    assert_eq!(found.source, ExitIpSource::Claude);
    let connects: Vec<_> = socks
        .connects()
        .into_iter()
        .map(|to| (to.host, to.port, to.is_domain))
        .collect();
    let address = CLAUDE_ADDRESS.to_string();
    assert_eq!(
        connects,
        [("8.8.8.8".to_owned(), 53, false), (address, 80, false)],
        "the proxy gets addresses only, and nothing is resolved on the Mac"
    );
}

/// Neither who asks nor for which account, and nothing that would pass it off as somebody else.
#[tokio::test]
async fn no_request_says_who_asks() {
    let socks = claude(SocksReply::Raw(
        "HTTP/1.1 200 OK\r\nSet-Cookie: id=1; Path=/\r\nContent-Length: 16\r\n\r\nip=198.51.100.9\n"
            .into(),
    ))
    .await;
    socks.reply(
        "trace.cm-test.invalid",
        80,
        SocksReply::Raw(
            "HTTP/1.1 500 Oops\r\nSet-Cookie: id=2\r\nContent-Length: 0\r\n\r\n".into(),
        ),
    );
    for host in ["ip.cm-test.invalid", "checkip.cm-test.invalid"] {
        socks.reply(host, 80, SocksReply::Http("nothing".into()));
    }
    for _ in 0..2 {
        check_claude_exit_with(&socks.proxy(), &service())
            .await
            .unwrap();
        check_exit_ip_with(&socks.proxy(), &service())
            .await
            .unwrap_err();
    }
    let request = |path: &str, host: &str| {
        format!("GET {path} HTTP/1.1\r\naccept: */*\r\nhost: {host}\r\n\r\n")
    };
    let once = [
        request("/cdn-cgi/trace", CLAUDE),
        request("/cdn-cgi/trace", "trace.cm-test.invalid"),
        request("/", "ip.cm-test.invalid"),
        request("/", "checkip.cm-test.invalid"),
    ];
    let sent: Vec<_> = socks.requests().into_iter().map(|(_, text)| text).collect();
    assert_eq!(sent, [once.clone(), once].concat());
}

#[tokio::test]
async fn claudes_site_leads_nowhere_else() {
    let socks = claude(SocksReply::Raw(
        "HTTP/1.1 302 Found\r\nLocation: http://trace.cm-test.invalid/\r\nContent-Length: 0\r\n\r\n"
            .into(),
    ))
    .await;
    let error = check_claude_exit_with(&socks.proxy(), &service())
        .await
        .unwrap_err();
    assert!(matches!(error, ExitIpError::Status(302)), "{error:?}");
    assert_eq!(socks.requests().len(), 1);

    socks.reply(
        &CLAUDE_ADDRESS.to_string(),
        80,
        SocksReply::Http("<html>Just a moment...</html>".into()),
    );
    let error = check_claude_exit_with(&socks.proxy(), &service())
        .await
        .unwrap_err();
    assert!(matches!(error, ExitIpError::NoAddress), "{error:?}");
}

#[tokio::test]
async fn a_name_that_cannot_be_looked_up_is_never_given_to_the_proxy() {
    let socks = MockSocks::start().await;
    let error = check_claude_exit_with(&socks.proxy(), &service())
        .await
        .unwrap_err();
    assert!(
        matches!(error, ExitIpError::Lookup(LookupError::Connect(_))),
        "{error:?}"
    );
    assert!(socks.connects().iter().all(|to| !to.is_domain));
}

#[tokio::test]
async fn an_address_in_the_place_of_the_name_is_not_looked_up() {
    let socks = claude(SocksReply::Http("ip=198.51.100.9\n".into())).await;
    let service = ExitIpService {
        claude_url: Url::parse(&format!("http://{CLAUDE_ADDRESS}/cdn-cgi/trace")).unwrap(),
        ..service()
    };
    check_claude_exit_with(&socks.proxy(), &service)
        .await
        .unwrap();
    assert_eq!(socks.connects().len(), 1);
}
