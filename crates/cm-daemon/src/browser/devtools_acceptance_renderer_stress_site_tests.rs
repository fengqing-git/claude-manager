use super::*;

const FONT: &[u8] = b"\0\x01\0\0cm-test-font-bytes";

async fn site() -> Site {
    Site::start("cm-stress-test".into(), vec![FONT.to_vec()])
        .await
        .unwrap()
}

async fn socks(site: &Site, address: [u8; 4], port: u16) -> (TcpStream, [u8; 10]) {
    let mut stream = TcpStream::connect((Ipv4Addr::LOCALHOST, site.shared.port))
        .await
        .unwrap();
    stream.write_all(&[5, 1, 0]).await.unwrap();
    let mut greeting = [0; 2];
    stream.read_exact(&mut greeting).await.unwrap();
    assert_eq!(greeting, [5, 0]);
    let mut request = vec![5, 1, 0, 1];
    request.extend_from_slice(&address);
    request.extend_from_slice(&port.to_be_bytes());
    stream.write_all(&request).await.unwrap();
    let mut reply = [0; 10];
    stream.read_exact(&mut reply).await.unwrap();
    (stream, reply)
}

async fn get(stream: &mut TcpStream, path: &str) -> (String, Vec<u8>) {
    stream
        .write_all(format!("GET {path} HTTP/1.1\r\nHost: fixture\r\n\r\n").as_bytes())
        .await
        .unwrap();
    let mut head = Vec::new();
    while !head.ends_with(b"\r\n\r\n") {
        head.push(stream.read_u8().await.unwrap());
        assert!(head.len() < 4096);
    }
    let head = String::from_utf8(head).unwrap();
    let length: usize = head
        .lines()
        .find_map(|line| line.strip_prefix("Content-Length: "))
        .unwrap()
        .parse()
        .unwrap();
    let mut body = vec![0; length];
    stream.read_exact(&mut body).await.unwrap();
    (head.lines().next().unwrap().to_owned(), body)
}

#[tokio::test]
async fn public_sites_are_served_inside_the_proxy_connection_with_keep_alive() {
    let site = site().await;
    let (mut stream, reply) = socks(&site, public_ip(3).octets(), site.shared.port).await;
    assert_eq!(reply[..2], [5, 0]);
    let (status, body) = get(&mut stream, "/cm-stress-test/doc/top/w1-t0/45").await;
    assert_eq!(status, "HTTP/1.1 200 OK");
    let body = String::from_utf8(body).unwrap();
    let frame = format!(
        "http://93.184.216.38:{}/cm-stress-test/doc/frame/w1-t0.f0/-",
        site.shared.port
    );
    assert!(body.contains(&frame), "{body}");
    let (status, font) = get(&mut stream, "/cm-stress-test/font/0").await;
    assert_eq!(
        (status.as_str(), font.as_slice()),
        ("HTTP/1.1 200 OK", FONT)
    );
    for path in [
        "/other/doc/top/w1-t0/-",
        "/cm-stress-test/doc/secure/w1-s/-",
        "/cm-stress-test/doc/frame/w1-f/12",
        "/cm-stress-test/doc/top/w1-t0/9",
        "/cm-stress-test/doc/top/UPPER/-",
        "/cm-stress-test/font/1",
    ] {
        assert_eq!(
            get(&mut stream, path).await.0,
            "HTTP/1.1 404 Not Found",
            "{path}"
        );
    }
    let observed = site.observe();
    assert_eq!(observed["requests"], 8);
    assert_eq!(observed["routes"]["top"], 1);
    assert_eq!(observed["connections"], 1);
}

#[tokio::test]
async fn other_destinations_are_refused_and_recorded() {
    let site = site().await;
    let (_, reply) = socks(&site, [8, 8, 8, 8], 53).await;
    assert_eq!(reply[..2], [5, 2]);
    let (_, reply) = socks(&site, public_ip(0).octets(), site.shared.port + 1).await;
    assert_eq!(reply[..2], [5, 2]);
    let observed = site.observe();
    assert_eq!(observed["refused_destinations"], 2);
    assert_eq!(observed["refused_examples"][0], "8.8.8.8:53");
}

#[tokio::test]
async fn the_secure_origin_serves_only_secure_documents_and_realm_scripts() {
    let site = site().await;
    let mut stream = TcpStream::connect((Ipv4Addr::LOCALHOST, site.host_port))
        .await
        .unwrap();
    let (status, body) = get(&mut stream, "/cm-stress-test/doc/secure/w2-s/01").await;
    assert_eq!(status, "HTTP/1.1 200 OK");
    assert!(String::from_utf8(body).unwrap().contains("\"secure\":true"));
    assert_eq!(
        get(&mut stream, "/cm-stress-test/doc/top/w2-t0/-").await.0,
        "HTTP/1.1 404 Not Found"
    );
    for (path, marker) in [
        ("/cm-stress-test/sw/w2-s.1/sw.js", "skipWaiting"),
        ("/cm-stress-test/shared.js", "onconnect"),
        ("/cm-stress-test/worker.js", "postMessage(cmEarly)"),
    ] {
        let (status, body) = get(&mut stream, path).await;
        assert_eq!(status, "HTTP/1.1 200 OK");
        assert!(String::from_utf8(body).unwrap().contains(marker), "{path}");
    }
    assert!(
        site.secure_url("x")
            .starts_with("http://host.cm.localhost:")
    );
}

#[test]
fn only_bounded_single_font_files_are_accepted() {
    let directory = tempfile::tempdir().unwrap();
    let font = directory.path().join("font.ttf");
    let other = directory.path().join("other.ttf");
    std::fs::write(&font, FONT).unwrap();
    std::fs::write(&other, b"ttcf-collection-bytes").unwrap();
    assert_eq!(
        load_fonts(std::slice::from_ref(&font)).unwrap(),
        vec![FONT.to_vec()]
    );
    assert!(load_fonts(&[other]).is_err());
    assert!(load_fonts(&[directory.path().join("missing.ttf")]).is_err());
}
