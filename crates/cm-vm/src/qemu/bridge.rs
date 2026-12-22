//! Shared SSH and filesystem services carried by the VM's private virtio-serial stream.
use super::PinnedFile;
use crate::{
    FileShareProvider, GuestChannel, GuestShareLayout, GuestStream, ShareSet, VmError, VmSpec,
};
use async_trait::async_trait;
use cm_guest_bridge::{
    mux::{Endpoint, Role, Service},
    sftp::{ConversationView, SharedDirectory, SharedRoots},
};
use std::io::{Read, Seek, SeekFrom};
use std::sync::{Arc, Mutex};

#[cfg(test)]
#[path = "bridge_tests.rs"]
mod tests;

pub struct GuestServices {
    pub guest: Arc<dyn GuestChannel>,
    pub shares: Arc<dyn FileShareProvider>,
}
#[async_trait]
pub trait ManagementBridge: Send + Sync + 'static {
    fn seed(&self) -> Result<crate::seed::GuestBridge, VmError>;
    async fn prepare(&self, spec: &VmSpec) -> Result<(), VmError>;
    async fn attach(&self, spec: &VmSpec, channel: GuestStream) -> Result<GuestServices, VmError>;
}

/// Dependencies are fixed Debian amd64 packages chosen and hashed by the packager.
pub struct SerialBridge {
    helper: PinnedFile,
    packages: Vec<PinnedFile>,
    previous_helpers: Vec<[u8; 32]>,
}
impl SerialBridge {
    pub fn new(helper: PinnedFile, packages: Vec<PinnedFile>) -> Self {
        Self {
            helper,
            packages,
            previous_helpers: Vec::new(),
        }
    }

    /// The hashes of bridges earlier official releases shipped, from the same signed release.
    #[must_use]
    pub fn with_previous_helpers(mut self, previous_helpers: Vec<[u8; 32]>) -> Self {
        self.previous_helpers = previous_helpers;
        self
    }
}
fn bytes(asset: &PinnedFile, limit: u64) -> Result<Vec<u8>, VmError> {
    let mut file = asset.verify()?;
    file.seek(SeekFrom::Start(0))
        .map_err(VmError::io("reading verified guest dependency"))?;
    let mut bytes = Vec::new();
    file.take(limit + 1)
        .read_to_end(&mut bytes)
        .map_err(VmError::io("reading verified guest dependency"))?;
    if bytes.len() as u64 > limit {
        return Err(VmError::InvalidSpec(
            "guest dependency exceeds size limit".into(),
        ));
    }
    Ok(bytes)
}
#[async_trait]
impl ManagementBridge for SerialBridge {
    fn seed(&self) -> Result<crate::seed::GuestBridge, VmError> {
        let mut packages = Vec::new();
        for package in &self.packages {
            let name = package
                .path
                .file_name()
                .and_then(|x| x.to_str())
                .ok_or_else(|| VmError::InvalidSpec("invalid guest package name".into()))?
                .to_owned();
            packages.push(crate::seed::GuestPackage {
                name,
                bytes: bytes(package, 96 << 20)?,
                sha256: package.sha256,
            });
        }
        let seed = crate::seed::GuestBridge {
            helper: bytes(&self.helper, 16 << 20)?,
            helper_sha256: self.helper.sha256,
            packages,
            previous_helpers: self.previous_helpers.clone(),
        };
        seed.validate()
            .map_err(|error| VmError::InvalidSpec(error.to_string()))?;
        Ok(seed)
    }
    async fn prepare(&self, _spec: &VmSpec) -> Result<(), VmError> {
        let helper = self.helper.clone();
        let packages = self.packages.clone();
        let previous = self.previous_helpers.clone();
        tokio::task::spawn_blocking(move || {
            Self::new(helper, packages)
                .with_previous_helpers(previous)
                .seed()
                .map(drop)
        })
        .await
        .map_err(|error| {
            VmError::StartFailed(format!("guest dependency verification task: {error}"))
        })?
    }
    async fn attach(&self, spec: &VmSpec, channel: GuestStream) -> Result<GuestServices, VmError> {
        let (endpoint, _incoming) = Endpoint::start(channel, Role::Host, &spec.id)
            .map_err(VmError::io("creating private management multiplexer"))?;
        let roots = Arc::new(SharedRoots::closed(spec.hidden.clone()));
        let service = Arc::new(Session {
            endpoint: endpoint.clone(),
            roots: roots.clone(),
            task: Mutex::new(None),
        });
        #[cfg(windows)]
        let task = tokio::spawn(windows_filesystem(endpoint, roots));
        #[cfg(not(windows))]
        let task = tokio::spawn(serve_filesystem(endpoint, roots));
        *service
            .task
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner) = Some(task);
        Ok(GuestServices {
            guest: service.clone(),
            shares: service,
        })
    }
}

/// SSH only: the host serves shared folders another way (macOS uses virtio-fs).
#[cfg(target_os = "macos")]
pub(super) fn ssh_channel(
    spec: &VmSpec,
    channel: GuestStream,
) -> Result<Arc<dyn GuestChannel>, VmError> {
    let (endpoint, _incoming) = Endpoint::start(channel, Role::Host, &spec.id)
        .map_err(VmError::io("creating private management multiplexer"))?;
    Ok(Arc::new(SshOnly { endpoint }))
}

#[cfg(target_os = "macos")]
struct SshOnly {
    endpoint: Endpoint,
}

#[cfg(target_os = "macos")]
impl Drop for SshOnly {
    fn drop(&mut self) {
        self.endpoint.close();
    }
}

#[cfg(target_os = "macos")]
#[async_trait]
impl GuestChannel for SshOnly {
    async fn connect(&self, port: u32) -> Result<GuestStream, VmError> {
        open_ssh(&self.endpoint, port).await
    }
}

async fn open_ssh(endpoint: &Endpoint, port: u32) -> Result<GuestStream, VmError> {
    if port != 22 {
        return Err(VmError::GuestConnect {
            port,
            message: "only authenticated SSH is exposed by management".into(),
        });
    }
    endpoint
        .open(Service::Ssh)
        .await
        .map(GuestStream::new)
        .map_err(VmError::io("opening private guest SSH stream"))
}

async fn serve_filesystem(endpoint: Endpoint, roots: Arc<SharedRoots>) {
    let opened = endpoint.open(Service::Filesystem).await;
    #[cfg(windows)]
    if let Err(error) = &opened {
        tracing::warn!(
            stage = "management_filesystem_open_failed",
            kind = ?error.kind(),
            "Windows guest management service did not open"
        );
    }
    if let Ok(stream) = opened {
        let _ = cm_guest_bridge::sftp::serve(stream, roots).await;
    }
    endpoint.close();
}

#[cfg(any(windows, test))]
struct CloseEndpoint(Endpoint);
#[cfg(any(windows, test))]
impl Drop for CloseEndpoint {
    fn drop(&mut self) {
        self.0.close();
    }
}

#[cfg(any(windows, test))]
fn windows_filesystem(
    endpoint: Endpoint,
    roots: Arc<SharedRoots>,
) -> impl std::future::Future<Output = ()> {
    // Create the guard before spawning so even an unpolled task closes its endpoint.
    let close = CloseEndpoint(endpoint.clone());
    async move {
        let _close = close;
        tracing::info!(
            stage = "management_handshake_waiting",
            "Waiting for the Windows guest management handshake"
        );
        loop {
            match endpoint.ready().await {
                Ok(()) => break,
                Err(error) if error.kind() == std::io::ErrorKind::TimedOut => {
                    tracing::info!(
                        stage = "management_handshake_waiting",
                        "Windows guest management handshake is still pending"
                    );
                }
                Err(error) => {
                    tracing::warn!(
                        stage = "management_handshake_failed",
                        kind = ?error.kind(),
                        "Windows guest management handshake failed"
                    );
                    return;
                }
            }
        }
        tracing::info!(
            stage = "management_handshake_ready",
            "Windows guest management handshake completed"
        );
        serve_filesystem(endpoint, roots).await;
    }
}

struct Session {
    endpoint: Endpoint,
    roots: Arc<SharedRoots>,
    task: Mutex<Option<tokio::task::JoinHandle<()>>>,
}
impl Drop for Session {
    fn drop(&mut self) {
        if let Some(task) = self
            .task
            .get_mut()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .take()
        {
            task.abort();
        }
    }
}
#[async_trait]
impl GuestChannel for Session {
    async fn connect(&self, port: u32) -> Result<GuestStream, VmError> {
        open_ssh(&self.endpoint, port).await
    }
}
#[async_trait]
impl FileShareProvider for Session {
    fn guest_mounts(&self) -> GuestShareLayout {
        GuestShareLayout {
            fs_type: "fuse.sshfs".into(),
            source: "cm:/".into(),
            root: "/mnt/cm".into(),
        }
    }
    async fn apply(&self, shares: &ShareSet) -> Result<(), VmError> {
        let roots = self.roots.clone();
        let shares = shares
            .0
            .iter()
            .map(|(key, dir)| SharedDirectory {
                key: key.as_str().to_owned(),
                path: dir.host_path.clone(),
                read_only: dir.read_only,
                conversations: dir.conversations.as_ref().map(|view| ConversationView {
                    library: view.library.clone(),
                    rules: view.rules.clone(),
                    origin_log: view.origin_log.clone(),
                    account: view.account.clone(),
                }),
            })
            .collect();
        tokio::task::spawn_blocking(move || roots.replace(shares))
            .await
            .map_err(|error| VmError::StartFailed(format!("shared folder update task: {error}")))?
            .map_err(VmError::io("applying private shared folders"))
    }
    fn admit_guest(&self) {
        self.roots.open();
    }
}
