//! `ImageCache` end to end against a tiny local HTTP server: manifest,
//! checksums, pinned builds, resumable download, extraction and installation.

#![allow(clippy::unwrap_used)]

use std::collections::HashMap;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

use cm_vm::image::{
    ArchiveDigest, BaseImage, ImageCache, ImageError, ImageProgress, ImageSource, PinnedImage,
};
use sha2::{Digest, Sha256, Sha512};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpListener;
use url::Url;

const VERSION: &str = "20260101-7";
const ARCHIVE: &str = "test-image-20260101-7.tar.xz";
const RAW: &str = "test-image-20260101-7.raw";

struct Server {
    files: HashMap<String, Vec<u8>>,
    honors_ranges: bool,
    /// Without `Content-Length` the body simply ends when the connection closes.
    declares_length: bool,
    log: Mutex<Vec<String>>,
}

impl Server {
    async fn start(files: HashMap<String, Vec<u8>>, honors_ranges: bool) -> (Arc<Self>, Url) {
        Self::launch(files, honors_ranges, true).await
    }

    async fn launch(
        files: HashMap<String, Vec<u8>>,
        honors_ranges: bool,
        declares_length: bool,
    ) -> (Arc<Self>, Url) {
        let server = Arc::new(Self {
            files,
            honors_ranges,
            declares_length,
            log: Mutex::new(Vec::new()),
        });
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let base = Url::parse(&format!(
            "http://{}/images/cloud/",
            listener.local_addr().unwrap()
        ))
        .unwrap();
        let shared = Arc::clone(&server);
        tokio::spawn(async move {
            while let Ok((socket, _)) = listener.accept().await {
                tokio::spawn(Arc::clone(&shared).handle(socket));
            }
        });
        (server, base)
    }

    async fn handle(self: Arc<Self>, mut socket: tokio::net::TcpStream) {
        let mut head = Vec::new();
        while !head.ends_with(b"\r\n\r\n") {
            let mut byte = [0u8; 1];
            if socket.read_exact(&mut byte).await.is_err() || head.len() > 16 * 1024 {
                return;
            }
            head.push(byte[0]);
        }
        let head = String::from_utf8_lossy(&head).into_owned();
        let path = head.split(' ').nth(1).unwrap_or_default().to_owned();
        let range = head
            .lines()
            .find_map(|line| {
                line.to_ascii_lowercase()
                    .strip_prefix("range: bytes=")
                    .map(str::to_owned)
            })
            .and_then(|range| range.trim_end_matches('-').parse::<usize>().ok());
        self.log.lock().unwrap().push(format!(
            "{path}{}",
            range
                .map(|start| format!(" from {start}"))
                .unwrap_or_default()
        ));

        let response = match self.files.get(path.trim_start_matches("/images/cloud/")) {
            None => (404, String::new(), Vec::new()),
            Some(body) => match range.filter(|_| self.honors_ranges) {
                Some(start) if start >= body.len() => (
                    416,
                    format!("Content-Range: bytes */{}\r\n", body.len()),
                    Vec::new(),
                ),
                Some(start) => (
                    206,
                    format!(
                        "Content-Range: bytes {start}-{}/{}\r\n",
                        body.len() - 1,
                        body.len()
                    ),
                    body[start..].to_vec(),
                ),
                None => (200, String::new(), body.clone()),
            },
        };
        let (status, extra, body) = response;
        let length = if self.declares_length {
            format!("Content-Length: {}\r\n", body.len())
        } else {
            String::new()
        };
        let header = format!("HTTP/1.1 {status} X\r\n{length}{extra}Connection: close\r\n\r\n");
        let _ = socket.write_all(header.as_bytes()).await;
        let _ = socket.write_all(&body).await;
        let _ = socket.shutdown().await;
    }

    fn requests(&self) -> Vec<String> {
        self.log.lock().unwrap().clone()
    }
}

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|byte| format!("{byte:02x}")).collect()
}

struct Fixture {
    disk: Vec<u8>,
    archive: Vec<u8>,
    files: HashMap<String, Vec<u8>>,
}

fn fixture() -> Fixture {
    let mut disk = vec![0u8; 3 << 20];
    disk[..4].copy_from_slice(b"GPT!");
    disk[(2 << 20)..(2 << 20) + 5].copy_from_slice(b"ext4!");

    let mut archive = Vec::new();
    {
        let encoder = liblzma::write::XzEncoder::new(&mut archive, 1);
        let mut builder = tar::Builder::new(encoder);
        let mut header = tar::Header::new_gnu();
        header.set_size(disk.len() as u64);
        header.set_mode(0o644);
        header.set_cksum();
        builder
            .append_data(&mut header, "disk.raw", disk.as_slice())
            .unwrap();
        let output = builder.into_inner().unwrap().finish().unwrap();
        Write::flush(output).unwrap();
    }

    let manifest = serde_json::json!({
        "apiVersion": "v1",
        "kind": "List",
        "items": [
            {"kind": "Build", "data": {"info": {"version": VERSION, "arch": "arm64"}}},
            {"kind": "Upload", "data": {"ref": format!("trixie/{VERSION}/{ARCHIVE}")}},
            {"kind": "Upload", "data": {"ref": format!("trixie/{VERSION}/{RAW}")}},
        ]
    });
    let sums = format!(
        "{}  {ARCHIVE}\n{}  {RAW}\n",
        hex(&Sha512::digest(&archive)),
        hex(&Sha512::digest(&disk))
    );
    let files = HashMap::from([
        (
            "trixie/latest/test-image.json".to_owned(),
            manifest.to_string().into_bytes(),
        ),
        (format!("trixie/{VERSION}/SHA512SUMS"), sums.into_bytes()),
        (format!("trixie/{VERSION}/{ARCHIVE}"), archive.clone()),
    ]);
    Fixture {
        disk,
        archive,
        files,
    }
}

fn cache(home: &Path, base: Url) -> ImageCache {
    let source = ImageSource {
        base_url: base,
        release: "trixie".into(),
        image_name: "test-image".into(),
    };
    ImageCache::new(
        home.join("components/linux"),
        home.join("downloads"),
        source,
    )
    .unwrap()
}

/// `ImageCache` keeps Windows x64 images in their own subdirectory.
fn native(directory: PathBuf) -> PathBuf {
    if cfg!(windows) {
        directory.join("amd64")
    } else {
        directory
    }
}

fn components_dir(home: &Path) -> PathBuf {
    native(home.join("components/linux"))
}

fn downloads_dir(home: &Path) -> PathBuf {
    native(home.join("downloads"))
}

fn partial_path(home: &Path) -> PathBuf {
    downloads_dir(home).join(format!("{VERSION}.tar.xz.part"))
}

fn archive_path(home: &Path) -> PathBuf {
    downloads_dir(home).join(format!("{VERSION}.tar.xz"))
}

#[tokio::test]
async fn installs_verifies_and_reuses_the_image() {
    let fixture = fixture();
    let (server, base) = Server::start(fixture.files.clone(), true).await;
    let home = tempfile::tempdir().unwrap();
    let cache = cache(home.path(), base);
    assert_eq!(cache.current().unwrap(), None);

    let image = cache.install_latest(&|_| {}).await.unwrap();
    assert_eq!(image.version, VERSION);
    assert_eq!(std::fs::read(&image.disk).unwrap(), fixture.disk);
    assert_eq!(cache.current().unwrap(), Some(image.clone()));
    assert!(!archive_path(home.path()).exists());

    let again = cache.install_latest(&|_| {}).await.unwrap();
    assert_eq!(again, image);
    let archive_requests = server
        .requests()
        .iter()
        .filter(|request| request.contains(ARCHIVE))
        .count();
    assert_eq!(archive_requests, 1, "{:?}", server.requests());
}

#[tokio::test]
async fn resumes_a_partial_download() {
    let fixture = fixture();
    let (server, base) = Server::start(fixture.files.clone(), true).await;
    let home = tempfile::tempdir().unwrap();
    std::fs::create_dir_all(downloads_dir(home.path())).unwrap();
    let half = fixture.archive.len() / 2;
    std::fs::write(partial_path(home.path()), &fixture.archive[..half]).unwrap();

    cache(home.path(), base)
        .install_latest(&|_| {})
        .await
        .unwrap();
    assert!(
        server.requests().contains(&format!(
            "/images/cloud/trixie/{VERSION}/{ARCHIVE} from {half}"
        )),
        "{:?}",
        server.requests()
    );
}

#[tokio::test]
async fn restarts_when_the_server_ignores_ranges() {
    let fixture = fixture();
    let (_server, base) = Server::start(fixture.files.clone(), false).await;
    let home = tempfile::tempdir().unwrap();
    std::fs::create_dir_all(downloads_dir(home.path())).unwrap();
    std::fs::write(partial_path(home.path()), &fixture.archive[..100]).unwrap();

    let image = cache(home.path(), base)
        .install_latest(&|_| {})
        .await
        .unwrap();
    assert_eq!(std::fs::read(image.disk).unwrap(), fixture.disk);
}

#[tokio::test]
async fn discards_a_corrupt_partial_download() {
    let fixture = fixture();
    let (_server, base) = Server::start(fixture.files.clone(), true).await;
    let home = tempfile::tempdir().unwrap();
    std::fs::create_dir_all(downloads_dir(home.path())).unwrap();
    std::fs::write(partial_path(home.path()), vec![0xAA; 1000]).unwrap();
    let cache = cache(home.path(), base);

    let error = cache.install_latest(&|_| {}).await.unwrap_err();
    assert!(
        matches!(error, ImageError::ChecksumMismatch { .. }),
        "{error}"
    );
    assert!(!partial_path(home.path()).exists());
    // The next attempt starts clean and succeeds.
    cache.install_latest(&|_| {}).await.unwrap();
}

#[tokio::test]
async fn rejects_an_archive_whose_disk_does_not_match() {
    let mut fixture = fixture();
    let sums = format!(
        "{}  {ARCHIVE}\n{}  {RAW}\n",
        hex(&Sha512::digest(&fixture.archive)),
        "00".repeat(64)
    );
    fixture
        .files
        .insert(format!("trixie/{VERSION}/SHA512SUMS"), sums.into_bytes());
    let (_server, base) = Server::start(fixture.files, true).await;
    let home = tempfile::tempdir().unwrap();
    let cache = cache(home.path(), base);

    let error = cache.install_latest(&|_| {}).await.unwrap_err();
    assert!(
        matches!(error, ImageError::ChecksumMismatch { ref file } if file == "disk.raw"),
        "{error}"
    );
    assert_eq!(cache.current().unwrap(), None);
    let leftovers: Vec<_> = std::fs::read_dir(components_dir(home.path()))
        .unwrap()
        .map(|entry| entry.unwrap().file_name())
        .collect();
    assert!(leftovers.is_empty(), "{leftovers:?}");
}

fn pinned(fixture: &Fixture, base: &Url) -> PinnedImage {
    PinnedImage {
        version: VERSION.into(),
        url: base.join(&format!("trixie/{VERSION}/{ARCHIVE}")).unwrap(),
        digest: ArchiveDigest::Sha256(hex(&Sha256::digest(&fixture.archive)).parse().unwrap()),
        size: fixture.archive.len() as u64,
        raw_sha512: Some(hex(&Sha512::digest(&fixture.disk)).parse().unwrap()),
    }
}

fn image_info(home: &Path) -> serde_json::Value {
    let path = components_dir(home).join(VERSION).join("image.json");
    serde_json::from_slice(&std::fs::read(path).unwrap()).unwrap()
}

fn assert_nothing_installed(cache: &ImageCache, home: &Path) {
    assert_eq!(cache.current().unwrap(), None);
    assert!(!partial_path(home).exists());
    assert!(!archive_path(home).exists());
    let leftovers: Vec<_> = std::fs::read_dir(components_dir(home))
        .map(|entries| entries.map(|entry| entry.unwrap().file_name()).collect())
        .unwrap_or_default();
    assert!(leftovers.is_empty(), "{leftovers:?}");
}

#[tokio::test]
async fn installs_an_image_pinned_by_sha512() {
    let fixture = fixture();
    let (_server, base) = Server::start(fixture.files.clone(), true).await;
    let home = tempfile::tempdir().unwrap();
    let cache = cache(home.path(), base.clone());
    let mut pinned = pinned(&fixture, &base);
    pinned.digest = ArchiveDigest::Sha512(hex(&Sha512::digest(&fixture.archive)).parse().unwrap());
    let image = cache.install_pinned(&pinned, &|_| {}).await.unwrap();
    assert_eq!(std::fs::read(&image.disk).unwrap(), fixture.disk);
    assert_eq!(
        image_info(home.path())["archive_sha512"],
        hex(&Sha512::digest(&fixture.archive))
    );

    let other = tempfile::tempdir().unwrap();
    let cache = self::cache(other.path(), base);
    pinned.digest = ArchiveDigest::Sha512("00".repeat(64).parse().unwrap());
    let error = cache.install_pinned(&pinned, &|_| {}).await.unwrap_err();
    assert!(
        matches!(error, ImageError::ChecksumMismatch { .. }),
        "{error}"
    );
}

#[tokio::test]
async fn installs_a_pinned_image() {
    let fixture = fixture();
    let (server, base) = Server::start(fixture.files.clone(), true).await;
    let home = tempfile::tempdir().unwrap();
    let cache = cache(home.path(), base.clone());
    let pinned = pinned(&fixture, &base);
    let events = Mutex::new(Vec::new());

    let image = cache
        .install_pinned(&pinned, &|event| events.lock().unwrap().push(event))
        .await
        .unwrap();

    assert_eq!(image.version, VERSION);
    assert_eq!(std::fs::read(&image.disk).unwrap(), fixture.disk);
    assert_eq!(cache.current().unwrap(), Some(image));
    assert!(!archive_path(home.path()).exists());
    assert!(!partial_path(home.path()).exists());
    assert_eq!(
        server.requests(),
        [format!("/images/cloud/trixie/{VERSION}/{ARCHIVE}")]
    );

    let events = events.into_inner().unwrap();
    let size = pinned.size;
    assert_eq!(events.first(), Some(&ImageProgress::Resolving));
    assert_eq!(events.last(), Some(&ImageProgress::Ready));
    let position = |wanted: fn(&ImageProgress) -> bool| events.iter().position(wanted).unwrap();
    let downloading = position(|event| matches!(event, ImageProgress::Downloading { .. }));
    let extracting = position(|event| matches!(event, ImageProgress::Extracting { .. }));
    assert!(downloading < extracting, "{events:?}");
    assert!(events.iter().all(|event| match event {
        ImageProgress::Downloading { received, total } => *total == Some(size) && *received <= size,
        _ => true,
    }));
    assert!(events.contains(&ImageProgress::Downloading {
        received: size,
        total: Some(size)
    }));

    let info = image_info(home.path());
    let ArchiveDigest::Sha256(sha256) = pinned.digest else {
        panic!("pinned by SHA-256")
    };
    assert_eq!(info["archive_sha256"], sha256.to_string());
    assert_eq!(info["archive_url"], pinned.url.as_str());
    assert_eq!(info["raw_checksum_verified"], true);
    assert!(info.get("archive_sha512").is_none(), "{info}");
}

#[tokio::test]
async fn reuses_an_installed_pinned_version_without_network() {
    let fixture = fixture();
    let (server, base) = Server::start(fixture.files.clone(), true).await;
    let home = tempfile::tempdir().unwrap();
    let cache = cache(home.path(), base.clone());
    let pinned = pinned(&fixture, &base);
    let image = cache.install_pinned(&pinned, &|_| {}).await.unwrap();
    let requests = server.requests();
    std::fs::write(components_dir(home.path()).join("current"), "20250101-1\n").unwrap();

    let events = Mutex::new(Vec::new());
    let again = cache
        .install_pinned(&pinned, &|event| events.lock().unwrap().push(event))
        .await
        .unwrap();

    assert_eq!(again, image);
    assert_eq!(cache.current().unwrap(), Some(image));
    assert_eq!(server.requests(), requests);
    assert_eq!(
        events.into_inner().unwrap(),
        [ImageProgress::Resolving, ImageProgress::Ready]
    );
}

#[tokio::test]
async fn resumes_an_interrupted_pinned_download() {
    let fixture = fixture();
    let (server, base) = Server::start(fixture.files.clone(), true).await;
    let home = tempfile::tempdir().unwrap();
    std::fs::create_dir_all(downloads_dir(home.path())).unwrap();
    let half = fixture.archive.len() / 2;
    std::fs::write(partial_path(home.path()), &fixture.archive[..half]).unwrap();
    let pinned = pinned(&fixture, &base);
    let events = Mutex::new(Vec::new());

    let image = cache(home.path(), base)
        .install_pinned(&pinned, &|event| events.lock().unwrap().push(event))
        .await
        .unwrap();

    assert_eq!(std::fs::read(image.disk).unwrap(), fixture.disk);
    assert_eq!(
        server.requests(),
        [format!(
            "/images/cloud/trixie/{VERSION}/{ARCHIVE} from {half}"
        )]
    );
    let first_download = events
        .into_inner()
        .unwrap()
        .into_iter()
        .find(|event| matches!(event, ImageProgress::Downloading { .. }));
    assert_eq!(
        first_download,
        Some(ImageProgress::Downloading {
            received: half as u64,
            total: Some(pinned.size)
        })
    );
}

#[tokio::test]
async fn reuses_a_complete_download_only_if_it_verifies() {
    let fixture = fixture();
    let (server, base) = Server::start(fixture.files.clone(), true).await;
    let pinned = pinned(&fixture, &base);

    let home = tempfile::tempdir().unwrap();
    std::fs::create_dir_all(downloads_dir(home.path())).unwrap();
    std::fs::write(archive_path(home.path()), &fixture.archive).unwrap();
    cache(home.path(), base.clone())
        .install_pinned(&pinned, &|_| {})
        .await
        .unwrap();
    assert!(server.requests().is_empty(), "{:?}", server.requests());
    assert!(!archive_path(home.path()).exists());

    let home = tempfile::tempdir().unwrap();
    std::fs::create_dir_all(downloads_dir(home.path())).unwrap();
    std::fs::write(archive_path(home.path()), vec![0xAA; fixture.archive.len()]).unwrap();
    let image = cache(home.path(), base)
        .install_pinned(&pinned, &|_| {})
        .await
        .unwrap();
    assert_eq!(std::fs::read(image.disk).unwrap(), fixture.disk);
    assert_eq!(server.requests().len(), 1, "{:?}", server.requests());
}

#[tokio::test]
async fn rejects_a_wrong_sha256_and_drops_the_partial_file() {
    let fixture = fixture();
    let (_server, base) = Server::start(fixture.files.clone(), true).await;
    let home = tempfile::tempdir().unwrap();
    let cache = cache(home.path(), base.clone());
    let pinned = PinnedImage {
        digest: ArchiveDigest::Sha256(hex(&Sha256::digest(b"another archive")).parse().unwrap()),
        ..pinned(&fixture, &base)
    };

    let error = cache.install_pinned(&pinned, &|_| {}).await.unwrap_err();

    assert!(
        matches!(error, ImageError::ChecksumMismatch { ref file } if file == ARCHIVE),
        "{error}"
    );
    assert_nothing_installed(&cache, home.path());
}

#[tokio::test]
async fn rejects_an_archive_of_the_wrong_size() {
    let fixture = fixture();
    let length = fixture.archive.len() as u64;
    for declares_length in [true, false] {
        let (_server, base) = Server::launch(fixture.files.clone(), true, declares_length).await;
        for size in [length - 1, length + 1] {
            let home = tempfile::tempdir().unwrap();
            let cache = cache(home.path(), base.clone());
            let pinned = PinnedImage {
                size,
                ..pinned(&fixture, &base)
            };

            let error = cache.install_pinned(&pinned, &|_| {}).await.unwrap_err();

            let context = format!("declares_length={declares_length} size={size}: {error}");
            if size < length {
                assert!(
                    matches!(error, ImageError::TooLarge { limit, .. } if limit == size),
                    "{context}"
                );
            } else {
                assert!(matches!(error, ImageError::Download(_)), "{context}");
            }
            assert_nothing_installed(&cache, home.path());
        }
    }
}

#[tokio::test]
async fn rejects_a_pinned_disk_whose_raw_digest_does_not_match() {
    let fixture = fixture();
    let (_server, base) = Server::start(fixture.files.clone(), true).await;
    let home = tempfile::tempdir().unwrap();
    let cache = cache(home.path(), base.clone());
    let pinned = PinnedImage {
        raw_sha512: Some("00".repeat(64).parse().unwrap()),
        ..pinned(&fixture, &base)
    };

    let error = cache.install_pinned(&pinned, &|_| {}).await.unwrap_err();

    assert!(
        matches!(error, ImageError::ChecksumMismatch { ref file } if file == "disk.raw"),
        "{error}"
    );
    assert_eq!(cache.current().unwrap(), None);
    let leftovers: Vec<_> = std::fs::read_dir(components_dir(home.path()))
        .unwrap()
        .map(|entry| entry.unwrap().file_name())
        .collect();
    assert!(leftovers.is_empty(), "{leftovers:?}");
}

#[tokio::test]
async fn refuses_unsafe_pinned_images_before_any_io() {
    let fixture = fixture();
    let (server, base) = Server::start(fixture.files.clone(), true).await;
    let home = tempfile::tempdir().unwrap();
    let cache = cache(home.path(), base.clone());
    let valid = pinned(&fixture, &base);
    let cases = [
        PinnedImage {
            url: Url::parse(&format!("http://example.com/{ARCHIVE}")).unwrap(),
            ..valid.clone()
        },
        PinnedImage {
            version: "latest".into(),
            ..valid.clone()
        },
        PinnedImage {
            version: format!("../{VERSION}"),
            ..valid.clone()
        },
        PinnedImage {
            size: (4 << 30) + 1,
            ..valid
        },
    ];

    for pinned in cases {
        let events = Mutex::new(Vec::new());
        let error = cache
            .install_pinned(&pinned, &|event| events.lock().unwrap().push(event))
            .await
            .unwrap_err();
        assert!(
            matches!(error, ImageError::Manifest(_) | ImageError::TooLarge { .. }),
            "{pinned:?}: {error}"
        );
        assert!(events.into_inner().unwrap().is_empty());
    }
    assert!(server.requests().is_empty(), "{:?}", server.requests());
    assert!(!home.path().join("downloads").exists());
    assert!(!home.path().join("components").exists());
}

#[tokio::test]
async fn reads_an_image_json_written_before_pinned_installs() {
    let fixture = fixture();
    let (server, base) = Server::start(fixture.files.clone(), true).await;
    let home = tempfile::tempdir().unwrap();
    let directory = components_dir(home.path()).join(VERSION);
    std::fs::create_dir_all(&directory).unwrap();
    std::fs::write(directory.join("disk.raw"), &fixture.disk).unwrap();
    let info = serde_json::json!({
        "version": VERSION,
        "archive_url": "https://example.invalid/image.tar.xz",
        "archive_sha512": hex(&Sha512::digest(&fixture.archive)),
        "raw_sha512": hex(&Sha512::digest(&fixture.disk)),
        "raw_checksum_verified": true,
        "disk_size": fixture.disk.len(),
    });
    std::fs::write(directory.join("image.json"), info.to_string()).unwrap();
    std::fs::write(
        components_dir(home.path()).join("current"),
        format!("{VERSION}\n"),
    )
    .unwrap();
    let cache = cache(home.path(), base.clone());
    let expected = BaseImage {
        version: VERSION.into(),
        disk: directory.join("disk.raw"),
        disk_size: fixture.disk.len() as u64,
    };

    assert_eq!(cache.current().unwrap(), Some(expected.clone()));
    let image = cache
        .install_pinned(&pinned(&fixture, &base), &|_| {})
        .await
        .unwrap();
    assert_eq!(image, expected);
    assert!(server.requests().is_empty(), "{:?}", server.requests());
}

/// Answers every request with a redirect to the same path on `target`, as a release site hands
/// its files to another host.
async fn redirector(target: Url) -> Url {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let origin = Url::parse(&format!("http://{}/", listener.local_addr().unwrap())).unwrap();
    tokio::spawn(async move {
        while let Ok((mut socket, _)) = listener.accept().await {
            let target = target.clone();
            tokio::spawn(async move {
                let mut head = Vec::new();
                while !head.ends_with(b"\r\n\r\n") {
                    let mut byte = [0u8; 1];
                    if socket.read_exact(&mut byte).await.is_err() {
                        return;
                    }
                    head.push(byte[0]);
                }
                let head = String::from_utf8_lossy(&head).into_owned();
                let path = head.split(' ').nth(1).unwrap_or_default();
                let location = target.join(path.trim_start_matches('/')).unwrap();
                let answer = format!(
                    "HTTP/1.1 302 Found\r\nLocation: {location}\r\nContent-Length: 0\r\nConnection: close\r\n\r\n"
                );
                let _ = socket.write_all(answer.as_bytes()).await;
                let _ = socket.shutdown().await;
            });
        }
    });
    origin
}

/// The fixture's pinned archive, asked for at `site` (which redirects to the file server).
fn pinned_at(fixture: &Fixture, site: &Url) -> PinnedImage {
    let mut pinned = pinned(fixture, site);
    pinned.url = site
        .join(&format!("images/cloud/trixie/{VERSION}/{ARCHIVE}"))
        .unwrap();
    pinned
}

#[tokio::test]
async fn follows_redirects_to_the_origins_allowed_and_resumes_through_them() {
    let fixture = fixture();
    let (server, base) = Server::start(fixture.files.clone(), true).await;
    let files = Url::parse(&base[..url::Position::BeforePath]).unwrap();
    let site = redirector(files.clone()).await;
    let home = tempfile::tempdir().unwrap();
    std::fs::create_dir_all(downloads_dir(home.path())).unwrap();
    let half = fixture.archive.len() / 2;
    std::fs::write(partial_path(home.path()), &fixture.archive[..half]).unwrap();
    let cache = cache(home.path(), base).with_redirect_origins(vec![site.clone(), files]);

    let image = cache
        .install_pinned(&pinned_at(&fixture, &site), &|_| {})
        .await
        .unwrap();
    assert_eq!(std::fs::read(&image.disk).unwrap(), fixture.disk);
    // The range survives the redirect.
    assert_eq!(
        server.requests(),
        [format!(
            "/images/cloud/trixie/{VERSION}/{ARCHIVE} from {half}"
        )]
    );
}

#[tokio::test]
async fn refuses_redirects_anywhere_else() {
    let fixture = fixture();
    let (server, base) = Server::start(fixture.files.clone(), true).await;
    let files = Url::parse(&base[..url::Position::BeforePath]).unwrap();
    let site = redirector(files).await;
    let home = tempfile::tempdir().unwrap();
    let cache = cache(home.path(), base).with_redirect_origins(vec![site.clone()]);

    let error = cache
        .install_pinned(&pinned_at(&fixture, &site), &|_| {})
        .await
        .unwrap_err();
    assert!(matches!(error, ImageError::Http { .. }), "{error}");
    assert!(server.requests().is_empty(), "{:?}", server.requests());
    assert_eq!(cache.current().unwrap(), None);
}
