//! The real services that tell where a proxy exits and where that is answer, although no request
//! says who asks. Each is asked once, through the SOCKS5 proxy at `CM_TEST_PROXY` (a port on
//! 127.0.0.1), and shown without the address it saw. Run with:
//!
//! ```text
//! cargo run -p cm-instance --example dev_socks -- --port 21080 &
//! CM_TEST_PROXY=21080 cargo test -p cm-instance --test real_exit_ip -- --ignored --nocapture
//! ```
#![allow(clippy::unwrap_used)]

use std::net::{IpAddr, Ipv4Addr};

use cm_instance::{
    ExitIp, ExitIpError, ExitIpService, GeolocationService, ProxyConfig, check_claude_exit_with,
    check_exit_ip_with,
};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpListener;
use url::Url;

/// Refuses every request, so that whoever comes next is asked.
async fn broken() -> Url {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let port = listener.local_addr().unwrap().port();
    tokio::spawn(async move {
        while let Ok((mut stream, _)) = listener.accept().await {
            tokio::spawn(async move {
                let _ = stream.read(&mut [0; 1024]).await;
                let refusal = b"HTTP/1.1 500 No\r\nContent-Length: 0\r\nConnection: close\r\n\r\n";
                let _ = stream.write_all(refusal).await;
            });
        }
    });
    Url::parse(&format!("http://127.0.0.1:{port}/")).unwrap()
}

fn shown(name: &str, found: &Result<ExitIp, ExitIpError>) -> bool {
    match found {
        Ok(found) => println!("{name}: {:?} in {:?}", found.country, found.latency),
        Err(ExitIpError::ServiceUnavailable(failures)) => println!("{name}: {failures}"),
        Err(error) => println!("{name}: {error:?}"),
    }
    found.is_ok()
}

#[tokio::test]
#[ignore = "asks the real services"]
async fn they_answer_whoever_asks() {
    let proxy = ProxyConfig {
        host: "127.0.0.1".into(),
        port: std::env::var("CM_TEST_PROXY").unwrap().parse().unwrap(),
        auth: None,
    };
    let (real, broken) = (ExitIpService::default(), broken().await);
    let mut answered = vec![shown(
        "claude.ai",
        &check_claude_exit_with(&proxy, &real).await,
    )];
    for (name, url) in [
        ("www.cloudflare.com", &real.trace_url),
        ("api.ipify.org", &real.fallback_url),
        ("checkip.amazonaws.com", &real.second_fallback_url),
    ] {
        let alone = |asked: &Url| {
            let only = if asked == url { url } else { &broken };
            only.clone()
        };
        let service = ExitIpService {
            claude_url: broken.clone(),
            trace_url: alone(&real.trace_url),
            fallback_url: alone(&real.fallback_url),
            second_fallback_url: alone(&real.second_fallback_url),
        };
        let found = check_exit_ip_with(&proxy, &service).await;
        answered.push(shown(name, &found));
    }
    let places = Url::parse("https://photon.komoot.io/api/").unwrap();
    let known = IpAddr::V4(Ipv4Addr::new(8, 8, 8, 8));
    let first = Url::parse("https://ipwho.is/").unwrap();
    let second = Url::parse("https://get.geojs.io/v1/ip/geo/").unwrap();
    let services = [
        GeolocationService::with_endpoints(places.clone(), first).unwrap(),
        GeolocationService::with_endpoints(places, broken)
            .unwrap()
            .with_fallback_endpoint(second)
            .unwrap(),
    ];
    for service in services {
        let found = service.location_for_ip(&proxy, known, true).await;
        println!("{found:?}");
        answered.push(found.is_ok());
    }
    let address = "1600 Pennsylvania Avenue NW, Washington, DC 20500";
    let found = GeolocationService::default().search(&proxy, address).await;
    println!("{found:?}");
    answered.push(found.is_ok());
    assert!(answered.iter().all(|is_answered| *is_answered));
}
