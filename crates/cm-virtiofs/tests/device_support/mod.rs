//! A fake vhost-user frontend: everything QEMU would do to the device.
#![allow(dead_code, unused_imports)]

mod guest;
mod handlers;

use std::io::{self, IoSlice, Read};
use std::os::fd::{AsFd, AsRawFd, BorrowedFd, RawFd};
use std::os::unix::net::UnixStream;
use std::sync::Arc;
use std::thread::{self, JoinHandle};
use std::time::Duration;

use cm_virtiofs::Handler;
use cm_virtiofs::vhost_user::{DeviceConfig, serve};
pub use guest::{Buffer, GuestRam, TestQueue, has_pending, wait_for_call_on};
pub use handlers::{FnHandler, Gate, gated_handler, reversing_handler};
use nix::sys::socket::{ControlMessage, MsgFlags, sendmsg};

pub const GET_FEATURES: u32 = 1;
pub const SET_FEATURES: u32 = 2;
pub const SET_OWNER: u32 = 3;
pub const RESET_OWNER: u32 = 4;
pub const SET_MEM_TABLE: u32 = 5;
pub const SET_VRING_NUM: u32 = 8;
pub const SET_VRING_ADDR: u32 = 9;
pub const SET_VRING_BASE: u32 = 10;
pub const GET_VRING_BASE: u32 = 11;
pub const SET_VRING_KICK: u32 = 12;
pub const SET_VRING_CALL: u32 = 13;
pub const SET_VRING_ERR: u32 = 14;
pub const GET_PROTOCOL_FEATURES: u32 = 15;
pub const SET_PROTOCOL_FEATURES: u32 = 16;
pub const GET_QUEUE_NUM: u32 = 17;
pub const SET_VRING_ENABLE: u32 = 18;

pub const VERSION: u32 = 1;
pub const REPLY: u32 = 1 << 2;
pub const NEED_REPLY: u32 = 1 << 3;
pub const VRING_NO_FD: u64 = 1 << 8;

pub const FEATURES: u64 = (1 << 28) | (1 << 30) | (1 << 32);
pub const PROTOCOL_FEATURES: u64 = (1 << 0) | (1 << 3);

pub const GUEST_BASE: u64 = 0x4000_0000;
pub const USER_BASE: u64 = 0x7000_0000_0000;
pub const RAM_SIZE: u64 = 8 * 1024 * 1024;
pub const QUEUE_SIZE: u16 = 16;

pub const NEXT: u16 = 1;
pub const WRITE: u16 = 2;
pub const INDIRECT: u16 = 4;
pub const NO_INTERRUPT: u16 = 1;

pub const TIMEOUT: Duration = Duration::from_secs(10);
/// Long enough for a device that wrongly went ahead to be caught doing it.
pub const SETTLE: Duration = Duration::from_millis(150);

/// The frontend's end of the connection, with `serve` running on the other end.
pub struct Frontend {
    pub socket: UnixStream,
    pub ram: Arc<GuestRam>,
    server: Option<JoinHandle<io::Result<()>>>,
}

impl Frontend {
    pub fn start(handler: Arc<dyn Handler>, config: DeviceConfig) -> Self {
        let (socket, backend) = UnixStream::pair().unwrap();
        let server = thread::spawn(move || serve(backend, handler, config));
        socket.set_read_timeout(Some(TIMEOUT)).unwrap();
        Self {
            socket,
            ram: Arc::new(GuestRam::new()),
            server: Some(server),
        }
    }

    /// Starts a device with default settings and goes through feature negotiation.
    pub fn negotiated(handler: Arc<dyn Handler>) -> Self {
        let frontend = Self::start(handler, DeviceConfig::default());
        frontend.negotiate();
        frontend
    }

    pub fn send_raw(&self, request: u32, flags: u32, payload: &[u8], fds: &[BorrowedFd<'_>]) {
        let mut bytes = Vec::with_capacity(12 + payload.len());
        bytes.extend_from_slice(&request.to_ne_bytes());
        bytes.extend_from_slice(&flags.to_ne_bytes());
        bytes.extend_from_slice(&(payload.len() as u32).to_ne_bytes());
        bytes.extend_from_slice(payload);
        let raw: Vec<RawFd> = fds.iter().map(AsRawFd::as_raw_fd).collect();
        let control = [ControlMessage::ScmRights(&raw)];
        let control: &[ControlMessage<'_>] = if raw.is_empty() { &[] } else { &control };
        let sent = sendmsg::<()>(
            self.socket.as_raw_fd(),
            &[IoSlice::new(&bytes)],
            control,
            MsgFlags::empty(),
            None,
        )
        .unwrap();
        assert_eq!(sent, bytes.len());
    }

    pub fn send(&self, request: u32, payload: &[u8], fds: &[BorrowedFd<'_>]) {
        self.send_raw(request, VERSION, payload, fds);
    }

    /// Reads one reply and checks that it answers `request`.
    pub fn read_reply(&self, request: u32) -> Vec<u8> {
        self.try_read_reply(request).unwrap()
    }

    pub fn try_read_reply(&self, request: u32) -> io::Result<Vec<u8>> {
        let mut socket = &self.socket;
        let mut header = [0u8; 12];
        socket.read_exact(&mut header)?;
        let field = |at: usize| {
            u32::from_ne_bytes([header[at], header[at + 1], header[at + 2], header[at + 3]])
        };
        assert_eq!(field(0), request);
        assert_eq!(field(4), VERSION | REPLY);
        let mut payload = vec![0; field(8) as usize];
        socket.read_exact(&mut payload)?;
        Ok(payload)
    }

    /// Sends with NEED_REPLY and returns the acknowledgement's value.
    pub fn send_acked(&self, request: u32, payload: &[u8], fds: &[BorrowedFd<'_>]) -> u64 {
        self.send_raw(request, VERSION | NEED_REPLY, payload, fds);
        as_u64(&self.read_reply(request))
    }

    fn expect_ack(&self, request: u32, payload: &[u8], fds: &[BorrowedFd<'_>]) {
        assert_eq!(
            self.send_acked(request, payload, fds),
            0,
            "request {request}"
        );
    }

    pub fn get_u64(&self, request: u32) -> u64 {
        self.send(request, &[], &[]);
        as_u64(&self.read_reply(request))
    }

    pub fn negotiate(&self) {
        assert_eq!(self.get_u64(GET_FEATURES), FEATURES);
        assert_eq!(self.get_u64(GET_PROTOCOL_FEATURES), PROTOCOL_FEATURES);
        self.send(SET_PROTOCOL_FEATURES, &PROTOCOL_FEATURES.to_ne_bytes(), &[]);
        assert_eq!(self.get_u64(GET_QUEUE_NUM), 2);
        self.expect_ack(SET_OWNER, &[], &[]);
        self.expect_ack(SET_FEATURES, &FEATURES.to_ne_bytes(), &[]);
    }

    pub fn set_memory_table(&self) {
        let fd = self.ram.descriptor();
        let payload = memory_table_payload(&[(GUEST_BASE, RAM_SIZE, USER_BASE, 0)]);
        self.expect_ack(SET_MEM_TABLE, &payload, &[fd.as_fd()]);
    }

    pub fn set_vring_addresses(&self, queue: &TestQueue) {
        let mut payload = Vec::new();
        payload.extend_from_slice(&queue.index.to_ne_bytes());
        payload.extend_from_slice(&0u32.to_ne_bytes());
        for address in [queue.table, queue.used, queue.avail] {
            payload.extend_from_slice(&(address - GUEST_BASE + USER_BASE).to_ne_bytes());
        }
        payload.extend_from_slice(&0u64.to_ne_bytes());
        self.expect_ack(SET_VRING_ADDR, &payload, &[]);
    }

    /// The order QEMU uses in `vhost_virtqueue_start`, up to the point where the ring is started.
    pub fn configure_ring(&self, queue: &TestQueue, base: u16) {
        let size = u32::from(queue.size);
        self.expect_ack(SET_VRING_NUM, &vring_state(queue.index, size), &[]);
        let base = u32::from(base);
        self.expect_ack(SET_VRING_BASE, &vring_state(queue.index, base), &[]);
        self.set_vring_addresses(queue);
        let reader = queue.kick_reader.as_ref().unwrap().as_fd();
        let value = u64::from(queue.index).to_ne_bytes();
        self.expect_ack(SET_VRING_KICK, &value, &[reader]);
        let writer = queue.call_writer.as_ref().unwrap().as_fd();
        self.expect_ack(SET_VRING_CALL, &value, &[writer]);
    }

    pub fn set_vring_enabled(&self, queue: &TestQueue, is_enabled: bool) {
        let state = vring_state(queue.index, u32::from(is_enabled));
        self.expect_ack(SET_VRING_ENABLE, &state, &[]);
    }

    pub fn start_ring(&self, queue: &TestQueue, base: u16) {
        self.configure_ring(queue, base);
        self.set_vring_enabled(queue, true);
    }

    /// Sends GET_VRING_BASE and returns the next available index it answers with.
    pub fn stop_ring(&self, queue: &TestQueue) -> u32 {
        self.send(GET_VRING_BASE, &vring_state(queue.index, 0), &[]);
        self.read_stop_reply(queue)
    }

    pub fn read_stop_reply(&self, queue: &TestQueue) -> u32 {
        let reply = self.read_reply(GET_VRING_BASE);
        assert_eq!(reply.len(), 8);
        assert_eq!(reply[0..4], queue.index.to_ne_bytes());
        u32::from_ne_bytes([reply[4], reply[5], reply[6], reply[7]])
    }

    pub fn has_server_finished(&self) -> bool {
        self.server.as_ref().is_none_or(JoinHandle::is_finished)
    }

    /// Closes the connection and returns what `serve` returned.
    pub fn disconnect(mut self) -> io::Result<()> {
        self.socket.shutdown(std::net::Shutdown::Both).unwrap();
        self.join_server()
    }

    /// What `serve` returned, without closing anything from this side.
    pub fn join_server(&mut self) -> io::Result<()> {
        self.server.take().unwrap().join().unwrap()
    }
}

pub fn as_u64(payload: &[u8]) -> u64 {
    u64::from_ne_bytes(payload.try_into().unwrap())
}

pub fn vring_state(index: u32, num: u32) -> Vec<u8> {
    let mut payload = Vec::with_capacity(8);
    payload.extend_from_slice(&index.to_ne_bytes());
    payload.extend_from_slice(&num.to_ne_bytes());
    payload
}

/// Regions are `(guest address, size, user address, mmap offset)`.
pub fn memory_table_payload(regions: &[(u64, u64, u64, u64)]) -> Vec<u8> {
    let mut payload = Vec::new();
    payload.extend_from_slice(&(regions.len() as u32).to_ne_bytes());
    payload.extend_from_slice(&0u32.to_ne_bytes());
    for (guest, size, user, offset) in regions {
        for value in [guest, size, user, offset] {
            payload.extend_from_slice(&value.to_ne_bytes());
        }
    }
    payload
}
