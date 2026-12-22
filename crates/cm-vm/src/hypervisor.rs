use std::io;
#[cfg(unix)]
use std::os::fd::OwnedFd;
use std::pin::Pin;
use std::sync::Arc;
use std::task::{Context, Poll};

use async_trait::async_trait;
use tokio::io::{AsyncRead, AsyncWrite, ReadBuf};
use tokio::sync::mpsc;

use crate::error::VmError;
use crate::spec::{HypervisorCaps, ShareSet, VmSpec};
use crate::usage::VmUsage;

/// A virtualization backend. One implementation per host platform.
#[async_trait]
pub trait Hypervisor: Send + Sync + 'static {
    fn caps(&self) -> HypervisorCaps;

    /// Optional verified Linux management assets to install through the NoCloud seed.
    fn guest_bridge_seed(&self) -> Result<Option<crate::seed::GuestBridge>, VmError> {
        Ok(None)
    }

    /// Checks that `spec` can be launched, without starting anything.
    async fn prepare(&self, spec: &VmSpec) -> Result<(), VmError>;

    /// Creates the VM in a stopped state. The caller wires up `nic_fds`
    /// before calling [`VmControl::start`], so no frame is ever unhandled.
    async fn launch(&self, spec: VmSpec) -> Result<LaunchedVm, VmError>;

    /// Linux reached SSH on this VM: whatever a backend kept for undoing its changes can go.
    async fn boot_succeeded(&self, _spec: &VmSpec) -> Result<(), VmError> {
        Ok(())
    }
}

pub struct LaunchedVm {
    pub control: Box<dyn VmControl>,
    /// One Ethernet transport per [`VmSpec::nics`] entry, in order.
    pub nic_fds: Vec<NicTransport>,
    pub guest: Arc<dyn GuestChannel>,
    pub shares: Arc<dyn FileShareProvider>,
    pub events: mpsc::Receiver<VmEvent>,
}

impl std::fmt::Debug for LaunchedVm {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter
            .debug_struct("LaunchedVm")
            .field("nic_fds", &self.nic_fds)
            .finish_non_exhaustive()
    }
}

/// A NIC is connected before the guest CPUs are resumed.
#[derive(Debug)]
pub enum NicTransport {
    #[cfg(unix)]
    Datagram(OwnedFd),
    /// QEMU's big-endian length-prefixed Ethernet stream.
    Stream(GuestStream),
}

/// Lifecycle control. Dropping it tears the VM down.
#[async_trait]
pub trait VmControl: Send + Sync {
    async fn start(&self) -> Result<(), VmError>;

    /// Asks the guest to power off; completion arrives as [`VmEvent::GuestStopped`].
    async fn request_stop(&self) -> Result<(), VmError>;

    /// Stops the VM immediately and waits until it is gone.
    async fn force_stop(&self) -> Result<(), VmError>;

    /// What the VM costs this computer now. Backends that cannot tell refuse.
    async fn usage(&self) -> Result<VmUsage, VmError> {
        Err(VmError::Unsupported("usage readings"))
    }
}

/// Byte streams to services inside the guest, independent of the guest network.
#[async_trait]
pub trait GuestChannel: Send + Sync {
    async fn connect(&self, port: u32) -> Result<GuestStream, VmError>;
}

#[async_trait]
pub trait FileShareProvider: Send + Sync {
    /// Where the shared folders appear inside the guest.
    fn guest_mounts(&self) -> GuestShareLayout;

    /// Replaces the whole share set; applying the same set twice is harmless.
    async fn apply(&self, shares: &ShareSet) -> Result<(), VmError>;

    /// The guest has shown its host key. A backend that can keep the folders from it until then
    /// serves them from here on.
    fn admit_guest(&self) {}
}

/// The guest sees every share as `<root>/<key>` once `source` is mounted at `root`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct GuestShareLayout {
    pub fs_type: String,
    pub source: String,
    pub root: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum VmEvent {
    Running,
    GuestStopped,
    Crashed(String),
    NicDisconnected(String),
}

pub(crate) trait GuestIo: AsyncRead + AsyncWrite + Send + Unpin {}

impl<T: AsyncRead + AsyncWrite + Send + Unpin> GuestIo for T {}

/// A connected stream to a guest port. Dropping it closes the connection.
pub struct GuestStream {
    io: Box<dyn GuestIo>,
}

impl GuestStream {
    /// Wraps any byte stream; public so other backends and test doubles can implement [`GuestChannel`].
    pub fn new(io: impl AsyncRead + AsyncWrite + Send + Unpin + 'static) -> Self {
        Self { io: Box::new(io) }
    }
}

impl std::fmt::Debug for GuestStream {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter
            .debug_struct("GuestStream")
            .finish_non_exhaustive()
    }
}

impl AsyncRead for GuestStream {
    fn poll_read(
        mut self: Pin<&mut Self>,
        context: &mut Context<'_>,
        buffer: &mut ReadBuf<'_>,
    ) -> Poll<io::Result<()>> {
        Pin::new(&mut *self.io).poll_read(context, buffer)
    }
}

impl AsyncWrite for GuestStream {
    fn poll_write(
        mut self: Pin<&mut Self>,
        context: &mut Context<'_>,
        buffer: &[u8],
    ) -> Poll<io::Result<usize>> {
        Pin::new(&mut *self.io).poll_write(context, buffer)
    }

    fn poll_flush(mut self: Pin<&mut Self>, context: &mut Context<'_>) -> Poll<io::Result<()>> {
        Pin::new(&mut *self.io).poll_flush(context)
    }

    fn poll_shutdown(mut self: Pin<&mut Self>, context: &mut Context<'_>) -> Poll<io::Result<()>> {
        Pin::new(&mut *self.io).poll_shutdown(context)
    }

    fn poll_write_vectored(
        mut self: Pin<&mut Self>,
        context: &mut Context<'_>,
        buffers: &[io::IoSlice<'_>],
    ) -> Poll<io::Result<usize>> {
        Pin::new(&mut *self.io).poll_write_vectored(context, buffers)
    }

    fn is_write_vectored(&self) -> bool {
        self.io.is_write_vectored()
    }
}
