//! An in-process stand-in for GitHub Releases, where the app's updates and the Linux image are
//! published (`docs/release.md`): the site (`github.com`), the host it hands downloads to
//! (`release-assets.githubusercontent.com`), and a host the app must never follow it to, each
//! on a loopback port of its own.
//!
//! As on GitHub, `…/releases/latest/download/<name>` redirects to the release marked latest,
//! `…/releases/download/<tag>/<name>` redirects to a fresh asset address (here good for one
//! request), and the asset host serves the bytes, honouring `Range`. Tests publish releases the
//! way the release pipeline does, with signed pointers and component lists, and make it fail.

use std::collections::{BTreeMap, HashMap};
use std::net::SocketAddr;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

use ed25519_dalek::SigningKey;
use jiff::Timestamp;
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::{TcpListener, TcpStream};
use tokio_util::sync::CancellationToken;

use super::FakeComponent;
use crate::auth::keys::{SigningKeys, key_id};
use crate::auth::signed::{Signed, VERSION};
use crate::releases::ReleaseConfig;

/// The repository the fake publishes in.
pub const FAKE_REPOSITORY: &str = "fake-owner/claude-manager";
const RELEASE_SEED: [u8; 32] = *b"claude-manager fake github key!!";
const OTHER_SEED: [u8; 32] = *b"claude-manager not a release key";
const REQUESTS_KEPT: usize = 10_000;

/// Which of the fake's hosts a request reached.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FakeHost {
    /// `github.com`.
    Site,
    /// Where the site hands downloads to.
    Assets,
    /// A host the app was never told about.
    Elsewhere,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FakeGitHubRequest {
    pub host: FakeHost,
    pub path: String,
    /// `Range`.
    pub range: Option<String>,
}

/// How the site fails until told otherwise.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FakeGitHubFailure {
    /// `429 Too Many Requests`.
    RateLimited,
    /// Connections close before any answer.
    Unreachable,
}

/// Who signs a document the fake publishes.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FakeSigner {
    /// The release key the fake's [`FakeGitHub::config`] trusts.
    Release,
    /// Some other key.
    Other,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Sabotage {
    CutAfter(usize),
    Tamper,
}

/// The fake GitHub. It stops when dropped.
pub struct FakeGitHub {
    shared: Arc<Shared>,
    stop: CancellationToken,
}

struct Shared {
    state: Mutex<State>,
    release_key: SigningKey,
    /// `http://127.0.0.1:<port>`, per host.
    site: String,
    assets: String,
    elsewhere: String,
}

#[derive(Default)]
struct State {
    /// By tag, then name.
    files: BTreeMap<String, BTreeMap<String, Arc<Vec<u8>>>>,
    latest: Option<String>,
    /// Asset addresses handed out and not used yet: (tag, name).
    tokens: HashMap<String, (String, String)>,
    issued: u64,
    failure: Option<FakeGitHubFailure>,
    sabotage: Option<Sabotage>,
    stall: bool,
    redirect_elsewhere: bool,
    requests: Vec<FakeGitHubRequest>,
}

impl Shared {
    fn lock(&self) -> MutexGuard<'_, State> {
        self.state.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

impl FakeGitHub {
    pub async fn start() -> Self {
        let bind = || async {
            let listener = TcpListener::bind("127.0.0.1:0")
                .await
                .expect("a loopback port is free");
            let address = listener.local_addr().expect("the listener has an address");
            (listener, address)
        };
        let (site, site_address) = bind().await;
        let (assets, assets_address) = bind().await;
        let (elsewhere, elsewhere_address) = bind().await;
        let shared = Arc::new(Shared {
            state: Mutex::new(State::default()),
            release_key: SigningKey::from_bytes(&RELEASE_SEED),
            site: origin(site_address),
            assets: origin(assets_address),
            elsewhere: origin(elsewhere_address),
        });
        let stop = CancellationToken::new();
        for (listener, host) in [
            (site, FakeHost::Site),
            (assets, FakeHost::Assets),
            (elsewhere, FakeHost::Elsewhere),
        ] {
            tokio::spawn(accept(listener, host, Arc::clone(&shared), stop.clone()));
        }
        Self { shared, stop }
    }

    /// The site, the repository and the release key, as a build of the app would know them.
    pub fn config(&self) -> ReleaseConfig {
        ReleaseConfig::new(&self.shared.site, FAKE_REPOSITORY, self.release_keys())
            .expect("the fake's site is a loopback origin")
            .with_asset_origins(&[&self.shared.assets])
            .expect("the fake's asset host is a loopback origin")
    }

    pub fn release_keys(&self) -> SigningKeys {
        SigningKeys::single(self.shared.release_key.verifying_key().to_bytes())
            .expect("the fake's release key is valid")
    }

    /// Where the release `tag` keeps `name`, as the app builds the address.
    pub fn download_url(&self, tag: &str, name: &str) -> String {
        format!(
            "{}/{FAKE_REPOSITORY}/releases/download/{tag}/{name}",
            self.shared.site
        )
    }

    /// The file name a release of the app has on `platform`.
    pub fn app_file_name(version: &str, platform: &str) -> String {
        super::releases::file_name(version, platform)
    }

    /// The Linux image version this build pins.
    pub fn linux_image_version() -> String {
        crate::components::source::pinned_version()
    }

    /// Publishes `bytes` as release `v<version>` of the app for `platform`, with its signed
    /// pointer and `notes` by language, and marks it latest.
    pub fn publish_app(
        &self,
        platform: &str,
        version: &str,
        bytes: Vec<u8>,
        notes: &[(&str, &str)],
    ) {
        let mut payload = Self::pointer_payload(platform, version, &bytes);
        if !notes.is_empty() {
            let notes: serde_json::Map<String, Value> = notes
                .iter()
                .map(|(language, text)| ((*language).to_owned(), json!(text)))
                .collect();
            payload["notes"] = Value::Object(notes);
        }
        self.upload(
            &format!("v{version}"),
            &Self::app_file_name(version, platform),
            bytes,
        );
        self.publish_pointer(version, platform, &payload, FakeSigner::Release);
    }

    /// The file name of a patch to `version` from `from` on `platform`.
    pub fn patch_file_name(version: &str, platform: &str, from: &str) -> String {
        if platform.starts_with("windows") {
            format!("Claude-Manager-{version}-{platform}-from-{from}-patch.exe")
        } else {
            format!("Claude-Manager-{version}-{platform}-from-{from}.cmpatch")
        }
    }

    /// Publishes release `v<version>` as [`Self::publish_app`] does, with `patch` as its patch
    /// from `from`, listed in the signed pointer.
    pub fn publish_app_with_patch(
        &self,
        platform: &str,
        version: &str,
        bytes: Vec<u8>,
        from: &str,
        patch: Vec<u8>,
    ) {
        let tag = format!("v{version}");
        let name = Self::patch_file_name(version, platform, from);
        let mut payload = Self::pointer_payload(platform, version, &bytes);
        payload["patches"] = json!([{
            "from": from,
            "file": name,
            "size": patch.len(),
            "sha256": hex(&Sha256::digest(&patch)),
        }]);
        self.upload(&tag, &Self::app_file_name(version, platform), bytes);
        self.upload(&tag, &name, patch);
        self.publish_pointer(version, platform, &payload, FakeSigner::Release);
    }

    /// The pointer the release pipeline writes for `bytes`; tests change it before publishing.
    pub fn pointer_payload(platform: &str, version: &str, bytes: &[u8]) -> Value {
        json!({
            "v": VERSION,
            "typ": "latest",
            "version": version,
            "platform": platform,
            "file": Self::app_file_name(version, platform),
            "size": bytes.len(),
            "sha256": hex(&Sha256::digest(bytes)),
            "createdAt": Timestamp::now(),
        })
    }

    /// Publishes `payload` as release `v<version>`'s pointer for `platform`, signed by
    /// `signer`, and marks the release latest.
    pub fn publish_pointer(
        &self,
        version: &str,
        platform: &str,
        payload: &Value,
        signer: FakeSigner,
    ) {
        let tag = format!("v{version}");
        let document = self.sign(payload, signer);
        self.upload(
            &tag,
            &format!("latest-{platform}.json"),
            serde_json::to_vec(&document).expect("signed documents serialize"),
        );
        self.lock().latest = Some(tag);
    }

    /// Publishes the Linux image release for `component.version`: the archive as
    /// `archive_name`, and the signed component list for `platform` naming it (its URL set to
    /// the archive's address there). The release is not marked latest.
    pub fn publish_linux_image(
        &self,
        platform: &str,
        mut component: FakeComponent,
        archive_name: &str,
        archive: Vec<u8>,
        signer: FakeSigner,
    ) {
        let tag = format!("linux-image-{}", component.version);
        component.url = self.download_url(&tag, archive_name);
        let mut entry = json!({
            "id": component.id,
            "kind": component.kind,
            "version": component.version,
            "url": component.url,
            "size": component.size,
        });
        for (key, value) in [
            ("sha512", component.sha512),
            ("sha256", component.sha256),
            ("rawSha512", component.raw_sha512),
        ] {
            if let Some(value) = value {
                entry[key] = json!(value);
            }
        }
        for (key, value) in component.extra {
            entry[key] = value;
        }
        let list = json!({
            "v": VERSION,
            "typ": "components",
            "platform": platform,
            "version": component.version,
            "components": [entry],
            "issuedAt": Timestamp::now(),
        });
        self.upload(&tag, archive_name, archive);
        let document = self.sign(&list, signer);
        self.upload(
            &tag,
            &format!("components-{platform}.json"),
            serde_json::to_vec(&document).expect("signed documents serialize"),
        );
    }

    /// Adds or replaces one file of the release `tag`.
    pub fn upload(&self, tag: &str, name: &str, bytes: Vec<u8>) {
        self.lock()
            .files
            .entry(tag.to_owned())
            .or_default()
            .insert(name.to_owned(), Arc::new(bytes));
    }

    /// Copies `name` from the release `from` to the release `to`, as the release pipeline
    /// carries over the pointer of a platform a release leaves out.
    pub fn carry_over(&self, from: &str, to: &str, name: &str) {
        let mut state = self.lock();
        let file = state
            .files
            .get(from)
            .and_then(|files| files.get(name))
            .cloned()
            .expect("the file to carry over is published");
        state
            .files
            .entry(to.to_owned())
            .or_default()
            .insert(name.to_owned(), file);
    }

    /// The release marked latest from now on (`None`: no release yet).
    pub fn mark_latest(&self, tag: Option<&str>) {
        self.lock().latest = tag.map(str::to_owned);
    }

    pub fn set_failure(&self, failure: Option<FakeGitHubFailure>) {
        self.lock().failure = failure;
    }

    /// The next asset download ends after `length` bytes.
    pub fn cut_next_download(&self, length: usize) {
        self.lock().sabotage = Some(Sabotage::CutAfter(length));
    }

    /// The next asset download serves bytes that differ from the published ones.
    pub fn tamper_next_download(&self) {
        self.lock().sabotage = Some(Sabotage::Tamper);
    }

    /// While set, downloads of files other than signed documents (`.json`) stop after half
    /// their bytes and the connection stays open.
    pub fn stall_downloads(&self, stall: bool) {
        self.lock().stall = stall;
    }

    /// While set, the site hands downloads to a host the app was never told about.
    pub fn redirect_downloads_elsewhere(&self, elsewhere: bool) {
        self.lock().redirect_elsewhere = elsewhere;
    }

    /// Every request so far, oldest first.
    pub fn requests(&self) -> Vec<FakeGitHubRequest> {
        self.lock().requests.clone()
    }

    fn sign(&self, payload: &Value, signer: FakeSigner) -> Signed {
        let key = match signer {
            FakeSigner::Release => self.shared.release_key.clone(),
            FakeSigner::Other => SigningKey::from_bytes(&OTHER_SEED),
        };
        let id = key_id(&key.verifying_key().to_bytes());
        Signed::sign(payload, &id, &key)
    }

    fn lock(&self) -> MutexGuard<'_, State> {
        self.shared.lock()
    }
}

impl Drop for FakeGitHub {
    fn drop(&mut self) {
        self.stop.cancel();
    }
}

fn origin(address: SocketAddr) -> String {
    format!("http://{address}")
}

async fn accept(
    listener: TcpListener,
    host: FakeHost,
    shared: Arc<Shared>,
    stop: CancellationToken,
) {
    loop {
        tokio::select! {
            () = stop.cancelled() => return,
            accepted = listener.accept() => {
                let Ok((socket, _)) = accepted else { continue };
                tokio::spawn(serve(socket, host, Arc::clone(&shared)));
            }
        }
    }
}

/// What to answer: a status with headers and a body, a redirect, or nothing at all.
enum Answer {
    Status(u16, String, Vec<u8>),
    Redirect(String),
    Asset {
        bytes: Arc<Vec<u8>>,
        start: Option<usize>,
        sabotage: Option<Sabotage>,
        stall: bool,
    },
    Hang,
}

async fn serve(mut socket: TcpStream, host: FakeHost, shared: Arc<Shared>) {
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
    let range = head.lines().find_map(|line| {
        let (name, value) = line.split_once(':')?;
        name.trim()
            .eq_ignore_ascii_case("range")
            .then(|| value.trim().to_owned())
    });
    let answer = {
        let mut state = shared.lock();
        if state.requests.len() >= REQUESTS_KEPT {
            state.requests.remove(0);
        }
        state.requests.push(FakeGitHubRequest {
            host,
            path: path.clone(),
            range: range.clone(),
        });
        match host {
            FakeHost::Site => site(&mut state, &shared, &path),
            FakeHost::Assets | FakeHost::Elsewhere => asset(&mut state, &path, range.as_deref()),
        }
    };
    let (status, headers, body) = match answer {
        Answer::Hang => return,
        Answer::Status(status, headers, body) => (status, headers, body),
        Answer::Redirect(location) => (302, format!("Location: {location}\r\n"), Vec::new()),
        Answer::Asset {
            bytes,
            start,
            sabotage,
            stall,
        } => {
            return send_asset(socket, &bytes, start, sabotage, stall).await;
        }
    };
    let header = format!(
        "HTTP/1.1 {status} X\r\nContent-Length: {}\r\n{headers}Connection: close\r\n\r\n",
        body.len()
    );
    let _ = socket.write_all(header.as_bytes()).await;
    let _ = socket.write_all(&body).await;
    let _ = socket.shutdown().await;
}

fn site(state: &mut State, shared: &Shared, path: &str) -> Answer {
    match state.failure {
        Some(FakeGitHubFailure::Unreachable) => return Answer::Hang,
        Some(FakeGitHubFailure::RateLimited) => {
            return Answer::Status(429, "Retry-After: 60\r\n".into(), b"rate limited".to_vec());
        }
        None => {}
    }
    let not_found = || Answer::Status(404, String::new(), b"Not Found".to_vec());
    let Some(rest) = path
        .strip_prefix('/')
        .and_then(|path| path.strip_prefix(FAKE_REPOSITORY))
        .and_then(|path| path.strip_prefix("/releases/"))
    else {
        return not_found();
    };
    if let Some(name) = rest.strip_prefix("latest/download/") {
        return match &state.latest {
            Some(tag) => Answer::Redirect(format!(
                "{}/{FAKE_REPOSITORY}/releases/download/{tag}/{name}",
                shared.site
            )),
            None => not_found(),
        };
    }
    let Some((tag, name)) = rest
        .strip_prefix("download/")
        .and_then(|rest| rest.split_once('/'))
    else {
        return not_found();
    };
    let exists = state
        .files
        .get(tag)
        .is_some_and(|files| files.contains_key(name));
    if !exists {
        return not_found();
    }
    state.issued += 1;
    let token = format!("asset-{}", state.issued);
    state
        .tokens
        .insert(token.clone(), (tag.to_owned(), name.to_owned()));
    let host = if state.redirect_elsewhere {
        &shared.elsewhere
    } else {
        &shared.assets
    };
    Answer::Redirect(format!("{host}/{token}?sig=fresh"))
}

fn asset(state: &mut State, path: &str, range: Option<&str>) -> Answer {
    let token = path
        .trim_start_matches('/')
        .split('?')
        .next()
        .unwrap_or_default();
    // Each address is good for one request, as if its signature had expired.
    let Some((tag, name)) = state.tokens.remove(token) else {
        return Answer::Status(403, String::new(), b"expired".to_vec());
    };
    let Some(bytes) = state
        .files
        .get(&tag)
        .and_then(|files| files.get(&name))
        .cloned()
    else {
        return Answer::Status(404, String::new(), Vec::new());
    };
    let start = range
        .and_then(|range| range.strip_prefix("bytes="))
        .and_then(|range| range.strip_suffix('-'))
        .and_then(|start| start.parse::<usize>().ok());
    if start.is_some_and(|start| start >= bytes.len()) {
        return Answer::Status(
            416,
            format!("Content-Range: bytes */{}\r\n", bytes.len()),
            Vec::new(),
        );
    }
    Answer::Asset {
        bytes,
        start,
        sabotage: state.sabotage.take(),
        stall: state.stall && !name.ends_with(".json"),
    }
}

async fn send_asset(
    mut socket: TcpStream,
    bytes: &[u8],
    start: Option<usize>,
    sabotage: Option<Sabotage>,
    stall: bool,
) {
    let mut body = bytes[start.unwrap_or(0)..].to_vec();
    let (status, range) = match start {
        Some(start) => (
            206,
            format!(
                "Content-Range: bytes {start}-{}/{}\r\n",
                bytes.len() - 1,
                bytes.len()
            ),
        ),
        None => (200, String::new()),
    };
    let header = format!(
        "HTTP/1.1 {status} X\r\nContent-Length: {}\r\n{range}Connection: close\r\n\r\n",
        body.len()
    );
    if socket.write_all(header.as_bytes()).await.is_err() {
        return;
    }
    let cut = match sabotage {
        Some(Sabotage::Tamper) => {
            if let Some(last) = body.last_mut() {
                *last ^= 0xff;
            }
            None
        }
        Some(Sabotage::CutAfter(length)) => Some(length),
        None => None,
    };
    if stall {
        let _ = socket.write_all(&body[..body.len() / 2]).await;
        let mut rest = [0u8; 1];
        // Holds the connection until the client gives up.
        let _ = socket.read(&mut rest).await;
        return;
    }
    let _ = socket
        .write_all(&body[..cut.unwrap_or(body.len()).min(body.len())])
        .await;
    let _ = socket.shutdown().await;
}

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|byte| format!("{byte:02x}")).collect()
}
