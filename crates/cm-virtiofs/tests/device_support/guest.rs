//! A guest driver's side of the device: its memory and its queues. Guest memory is a file, so
//! tests touch it with ordinary file I/O while the device maps it.

use std::fs::File;
use std::io::{Read, pipe};
use std::os::fd::{AsFd, OwnedFd};
use std::os::unix::fs::FileExt;
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};
use std::thread;
use std::time::Instant;

use nix::poll::{PollFd, PollFlags, poll};

use super::{GUEST_BASE, NEXT, QUEUE_SIZE, RAM_SIZE, TIMEOUT, WRITE};

const FIRST_BUFFER: u64 = GUEST_BASE + 0x10_0000;

pub struct GuestRam {
    file: File,
    next_buffer: AtomicU64,
}

impl GuestRam {
    pub fn new() -> Self {
        let file = tempfile::tempfile().unwrap();
        file.set_len(RAM_SIZE).unwrap();
        Self {
            file,
            next_buffer: AtomicU64::new(FIRST_BUFFER),
        }
    }

    pub fn descriptor(&self) -> OwnedFd {
        self.file.try_clone().unwrap().into()
    }

    pub fn write(&self, guest_address: u64, bytes: &[u8]) {
        self.file
            .write_all_at(bytes, guest_address - GUEST_BASE)
            .unwrap();
    }

    pub fn read(&self, guest_address: u64, len: usize) -> Vec<u8> {
        let mut out = vec![0; len];
        self.file
            .read_exact_at(&mut out, guest_address - GUEST_BASE)
            .unwrap();
        out
    }

    pub fn write_u16(&self, guest_address: u64, value: u16) {
        self.write(guest_address, &value.to_le_bytes());
    }

    pub fn read_u16(&self, guest_address: u64) -> u16 {
        let bytes = self.read(guest_address, 2);
        u16::from_le_bytes([bytes[0], bytes[1]])
    }

    /// Reserves a buffer in guest memory.
    pub fn allocate(&self, len: u64) -> u64 {
        self.next_buffer.fetch_add(len.max(16), Ordering::Relaxed)
    }

    /// Reserves a buffer holding `bytes`.
    pub fn store(&self, bytes: &[u8]) -> u64 {
        let address = self.allocate(bytes.len() as u64);
        self.write(address, bytes);
        address
    }

    pub fn write_descriptor(
        &self,
        table: u64,
        index: u16,
        address: u64,
        len: u32,
        flags: u16,
        next: u16,
    ) {
        let mut raw = Vec::with_capacity(16);
        raw.extend_from_slice(&address.to_le_bytes());
        raw.extend_from_slice(&len.to_le_bytes());
        raw.extend_from_slice(&flags.to_le_bytes());
        raw.extend_from_slice(&next.to_le_bytes());
        self.write(table + u64::from(index) * 16, &raw);
    }
}

/// One buffer of a chain.
#[derive(Clone, Copy)]
pub struct Buffer {
    pub address: u64,
    pub len: u32,
    pub is_writable: bool,
}

impl Buffer {
    pub fn readable(address: u64, len: u32) -> Self {
        Self {
            address,
            len,
            is_writable: false,
        }
    }

    pub fn writable(address: u64, len: u32) -> Self {
        Self {
            address,
            len,
            is_writable: true,
        }
    }
}

/// A guest driver's view of one queue.
pub struct TestQueue {
    pub index: u32,
    pub size: u16,
    pub table: u64,
    pub avail: u64,
    pub used: u64,
    next_descriptor: u16,
    next_avail: u16,
    next_used_seen: u16,
    pub(super) kick_reader: Option<OwnedFd>,
    kick_writer: Option<OwnedFd>,
    call_reader: Option<OwnedFd>,
    pub(super) call_writer: Option<OwnedFd>,
    ram: Arc<GuestRam>,
}

impl TestQueue {
    pub fn new(ram: &Arc<GuestRam>, index: u32) -> Self {
        let base = GUEST_BASE + u64::from(index) * 0x1_0000;
        let mut queue = Self {
            index,
            size: QUEUE_SIZE,
            table: base,
            avail: base + 0x2000,
            used: base + 0x4000,
            next_descriptor: 0,
            next_avail: 0,
            next_used_seen: 0,
            kick_reader: None,
            kick_writer: None,
            call_reader: None,
            call_writer: None,
            ram: Arc::clone(ram),
        };
        queue.renew_pipes();
        queue
    }

    /// QEMU creates new notifiers each time it starts the device.
    pub fn renew_pipes(&mut self) {
        let (kick_reader, kick_writer) = pipe().unwrap();
        let (call_reader, call_writer) = pipe().unwrap();
        self.kick_reader = Some(kick_reader.into());
        self.kick_writer = Some(kick_writer.into());
        self.call_reader = Some(call_reader.into());
        self.call_writer = Some(call_writer.into());
    }

    /// What a guest does when it resets the device and sets the ring up from scratch.
    pub fn reset_ring(&mut self) {
        self.ram.write(self.avail, &[0; 4]);
        self.ram.write(self.used, &[0; 4]);
        self.next_descriptor = 0;
        self.next_avail = 0;
        self.next_used_seen = 0;
    }

    pub fn kick(&self) {
        let writer = self.kick_writer.as_ref().unwrap();
        nix::unistd::write(writer, &1u64.to_ne_bytes()).unwrap();
    }

    pub fn wait_for_call(&self) {
        wait_for_call_on(self.call_reader.as_ref().unwrap());
    }

    pub fn has_pending_call(&self) -> bool {
        has_pending(self.call_reader.as_ref().unwrap())
    }

    /// Chains `buffers` in the descriptor table and returns the head, without publishing it.
    pub fn add_chain(&mut self, buffers: &[Buffer]) -> u16 {
        let head = self.next_descriptor;
        for (position, buffer) in buffers.iter().enumerate() {
            let index = (head + position as u16) % self.size;
            let is_last = position + 1 == buffers.len();
            let next = (index + 1) % self.size;
            let mut flags = if is_last { 0 } else { NEXT };
            if buffer.is_writable {
                flags |= WRITE;
            }
            self.ram
                .write_descriptor(self.table, index, buffer.address, buffer.len, flags, next);
        }
        self.next_descriptor = (head + buffers.len() as u16) % self.size;
        head
    }

    /// Makes a head available, without kicking.
    pub fn publish(&mut self, head: u16) {
        let slot = u64::from(self.next_avail % self.size);
        self.ram.write_u16(self.avail + 4 + slot * 2, head);
        self.next_avail = self.next_avail.wrapping_add(1);
        self.ram.write_u16(self.avail + 2, self.next_avail);
    }

    pub fn submit(&mut self, buffers: &[Buffer]) -> u16 {
        let head = self.add_chain(buffers);
        self.publish(head);
        self.kick();
        head
    }

    pub fn set_avail_flags(&self, flags: u16) {
        self.ram.write_u16(self.avail, flags);
    }

    pub fn set_avail_index(&self, index: u16) {
        self.ram.write_u16(self.avail + 2, index);
    }

    pub fn used_index(&self) -> u16 {
        self.ram.read_u16(self.used + 2)
    }

    /// `(head, length)` of a used-ring slot.
    pub fn used_entry(&self, position: u16) -> (u32, u32) {
        let slot = u64::from(position % self.size);
        let bytes = self.ram.read(self.used + 4 + slot * 8, 8);
        (
            u32::from_le_bytes([bytes[0], bytes[1], bytes[2], bytes[3]]),
            u32::from_le_bytes([bytes[4], bytes[5], bytes[6], bytes[7]]),
        )
    }

    /// Waits for used.idx to reach `target` when no call notification can be relied on.
    pub fn wait_for_used_index(&self, target: u16) {
        let deadline = Instant::now() + TIMEOUT;
        while self.used_index() != target {
            assert!(Instant::now() < deadline, "used.idx did not reach {target}");
            thread::yield_now();
        }
    }

    /// Waits for call notifications until `count` more chains are finished, and returns them.
    pub fn wait_for_used(&mut self, count: u16) -> Vec<(u32, u32)> {
        let target = self.next_used_seen.wrapping_add(count);
        while self.used_index() != target {
            self.wait_for_call();
        }
        let entries = (0..count)
            .map(|offset| self.used_entry(self.next_used_seen.wrapping_add(offset)))
            .collect();
        self.next_used_seen = target;
        entries
    }
}

pub fn wait_for_call_on(call_reader: &OwnedFd) {
    let mut poll_fds = [PollFd::new(call_reader.as_fd(), PollFlags::POLLIN)];
    let timeout = u16::try_from(TIMEOUT.as_millis()).unwrap();
    let ready = poll(&mut poll_fds, timeout).unwrap();
    assert_eq!(ready, 1, "no call notification arrived");
    let mut value = [0u8; 8];
    let mut file = File::from(call_reader.try_clone().unwrap());
    file.read_exact(&mut value).unwrap();
    assert_eq!(u64::from_ne_bytes(value), 1);
}

pub fn has_pending(reader: &OwnedFd) -> bool {
    let mut poll_fds = [PollFd::new(reader.as_fd(), PollFlags::POLLIN)];
    poll(&mut poll_fds, 0u16).unwrap() == 1
}
