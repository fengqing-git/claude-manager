//! What the public API cannot show: when guest memory is actually unmapped.

use std::io::pipe;
use std::os::fd::OwnedFd;
use std::os::unix::fs::FileExt;
use std::sync::{Arc, Condvar, Mutex, Weak, mpsc};
use std::thread;
use std::time::Duration;

use super::device::{Device, Response};
use super::message::{
    Header, SET_FEATURES, SET_MEM_TABLE, SET_VRING_ADDR, SET_VRING_ENABLE, SET_VRING_KICK,
    SET_VRING_NUM,
};
use super::socket::Message;
use super::*;
use crate::transport::{ReplyBody, RequestBody};
use crate::virtio::guest_memory::GuestMemory;

const GUEST: u64 = 0x4000_0000;
const USER: u64 = 0x7000_0000_0000;
const SIZE: u64 = 1024 * 1024;
const DESCRIPTORS: u64 = 0;
const AVAIL: u64 = 0x1000;
const USED: u64 = 0x2000;
const BUFFER: u64 = 0x3000;
const QUEUE_SIZE: u32 = 4;
const INDIRECT_DESC_AND_VERSION: u64 = (1 << 28) | (1 << 32) | (1 << 30);
const REQUEST_QUEUE: u32 = 1;

#[derive(Default)]
struct GatedHandler {
    state: Mutex<(bool, usize)>,
    changed: Condvar,
}

impl GatedHandler {
    fn wait_entered(&self) {
        let state = self.state.lock().unwrap();
        let (_state, timeout) = self
            .changed
            .wait_timeout_while(state, Duration::from_secs(10), |state| state.1 == 0)
            .unwrap();
        assert!(!timeout.timed_out());
    }

    fn open(&self) {
        self.state.lock().unwrap().0 = true;
        self.changed.notify_all();
    }
}

impl Handler for GatedHandler {
    fn handle(&self, _: &mut dyn RequestBody, _: &mut dyn ReplyBody) -> bool {
        let mut state = self.state.lock().unwrap();
        state.1 += 1;
        self.changed.notify_all();
        while !state.0 {
            state = self.changed.wait(state).unwrap();
        }
        false
    }
}

fn message(request: u32, payload: Vec<u8>, fds: Vec<OwnedFd>) -> Message {
    Message {
        header: Header {
            request,
            flags: 1,
            size: payload.len() as u32,
        },
        payload,
        fds,
    }
}

fn u64s(values: &[u64]) -> Vec<u8> {
    values.iter().flat_map(|v| v.to_ne_bytes()).collect()
}

fn vring_state(index: u32, num: u32) -> Vec<u8> {
    u64s(&[u64::from(index) | (u64::from(num) << 32)])
}

fn memory_table(file: &std::fs::File) -> Message {
    let payload = u64s(&[1, GUEST, SIZE, USER, 0]);
    let fd: OwnedFd = file.try_clone().unwrap().into();
    message(SET_MEM_TABLE, payload, vec![fd])
}

fn apply(device: &mut Device, message: Message) {
    assert!(matches!(device.handle(message).unwrap(), Response::Done));
}

/// A device with the request queue running on memory from `file`, and one chain on its way to
/// the handler.
fn device_with_chain_in_flight(handler: &Arc<GatedHandler>, file: &std::fs::File) -> Device {
    file.set_len(SIZE).unwrap();
    let mut descriptor = Vec::new();
    descriptor.extend_from_slice(&(GUEST + BUFFER).to_le_bytes());
    descriptor.extend_from_slice(&8u32.to_le_bytes());
    descriptor.extend_from_slice(&[0u8; 4]);
    file.write_all_at(&descriptor, DESCRIPTORS).unwrap();
    file.write_all_at(&1u16.to_le_bytes(), AVAIL + 2).unwrap();

    let config = DeviceConfig {
        queue_size: 16,
        workers: 2,
    };
    let dynamic: Arc<dyn Handler> = Arc::clone(handler) as Arc<dyn Handler>;
    let mut device = Device::new(dynamic, &config).unwrap();
    apply(
        &mut device,
        message(SET_FEATURES, u64s(&[INDIRECT_DESC_AND_VERSION]), Vec::new()),
    );
    apply(&mut device, memory_table(file));
    apply(
        &mut device,
        message(
            SET_VRING_NUM,
            vring_state(REQUEST_QUEUE, QUEUE_SIZE),
            Vec::new(),
        ),
    );
    let address = u64s(&[
        u64::from(REQUEST_QUEUE),
        USER + DESCRIPTORS,
        USER + USED,
        USER + AVAIL,
        0,
    ]);
    apply(&mut device, message(SET_VRING_ADDR, address, Vec::new()));
    let (kick, _kick_writer) = pipe().unwrap();
    apply(
        &mut device,
        message(
            SET_VRING_KICK,
            u64s(&[u64::from(REQUEST_QUEUE)]),
            vec![kick.into()],
        ),
    );
    apply(
        &mut device,
        message(SET_VRING_ENABLE, vring_state(REQUEST_QUEUE, 1), Vec::new()),
    );
    handler.wait_entered();
    device
}

fn weak_memory(device: &Device) -> Weak<GuestMemory> {
    Arc::downgrade(device.memory().unwrap())
}

#[test]
fn a_new_memory_table_unmaps_the_old_one_only_after_chains_finish() {
    let handler = Arc::new(GatedHandler::default());
    let file = tempfile::tempfile().unwrap();
    let mut device = device_with_chain_in_flight(&handler, &file);
    let old_memory = weak_memory(&device);

    let replacement = memory_table(&file);
    let (finished_sender, finished) = mpsc::channel();
    let replacing = thread::spawn(move || {
        apply(&mut device, replacement);
        finished_sender.send(()).unwrap();
        device
    });

    assert!(finished.recv_timeout(Duration::from_millis(200)).is_err());
    assert!(old_memory.upgrade().is_some());

    handler.open();
    finished.recv_timeout(Duration::from_secs(10)).unwrap();
    assert!(
        old_memory.upgrade().is_none(),
        "the old mappings are gone once the table is acknowledged"
    );

    let device = replacing.join().unwrap();
    let new_memory = weak_memory(&device);
    device.shut_down();
    assert!(new_memory.upgrade().is_none());
}

#[test]
fn shutting_down_waits_for_chains_and_unmaps_guest_memory() {
    let handler = Arc::new(GatedHandler::default());
    let file = tempfile::tempfile().unwrap();
    let device = device_with_chain_in_flight(&handler, &file);
    let memory = weak_memory(&device);

    let (finished_sender, finished) = mpsc::channel();
    let shutting_down = thread::spawn(move || {
        device.shut_down();
        finished_sender.send(()).unwrap();
    });
    assert!(finished.recv_timeout(Duration::from_millis(200)).is_err());
    assert!(memory.upgrade().is_some());

    handler.open();
    finished.recv_timeout(Duration::from_secs(10)).unwrap();
    shutting_down.join().unwrap();
    assert!(memory.upgrade().is_none());
    assert_eq!(Arc::strong_count(&handler), 1);
}

#[test]
fn rejects_an_invalid_configuration() {
    let handler: Arc<dyn Handler> = Arc::new(GatedHandler::default());
    for config in [
        DeviceConfig {
            queue_size: 1000,
            workers: 1,
        },
        DeviceConfig {
            queue_size: 0,
            workers: 1,
        },
        DeviceConfig {
            queue_size: 16,
            workers: 0,
        },
    ] {
        let (socket, _peer) = UnixStream::pair().unwrap();
        let error = serve(socket, Arc::clone(&handler), config).unwrap_err();
        assert_eq!(error.kind(), io::ErrorKind::InvalidInput);
    }
}
