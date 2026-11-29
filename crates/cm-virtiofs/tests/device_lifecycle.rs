//! Negotiation, ring states and notification descriptors, in the order QEMU uses them.

#![allow(clippy::unwrap_used)]

mod device_support;

use std::os::fd::{AsFd, OwnedFd};
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::thread;

use cm_virtiofs::vhost_user::DeviceConfig;
use cm_virtiofs::{ReplyBody, RequestBody};
use device_support::{
    Buffer, FEATURES, FnHandler, Frontend, SET_FEATURES, SET_VRING_CALL, SET_VRING_ERR, TestQueue,
    VRING_NO_FD, reversing_handler, wait_for_call_on,
};

#[test]
fn default_configuration_matches_the_design() {
    let config = DeviceConfig::default();
    assert_eq!(config.queue_size, 1024);
    assert_eq!(config.workers, 16);
}

#[test]
fn negotiates_features_and_reports_two_queues() {
    let frontend = Frontend::negotiated(reversing_handler());
    frontend.disconnect().unwrap();
}

#[test]
fn a_ring_waits_for_its_enable_message() {
    let frontend = Frontend::negotiated(reversing_handler());
    frontend.set_memory_table();
    let mut queue = TestQueue::new(&frontend.ram, 1);
    frontend.configure_ring(&queue, 0);

    let input = frontend.ram.store(b"ok");
    let output = frontend.ram.allocate(16);
    queue.submit(&[Buffer::readable(input, 2), Buffer::writable(output, 16)]);
    thread::sleep(device_support::SETTLE);
    assert_eq!(queue.used_index(), 0);

    frontend.set_vring_enabled(&queue, true);
    assert_eq!(queue.wait_for_used(1), [(0, 2)]);
    frontend.disconnect().unwrap();
}

#[test]
fn a_disabled_ring_stops_taking_chains() {
    let frontend = Frontend::negotiated(reversing_handler());
    frontend.set_memory_table();
    let mut queue = TestQueue::new(&frontend.ram, 1);
    frontend.start_ring(&queue, 0);
    frontend.set_vring_enabled(&queue, false);

    let input = frontend.ram.store(b"ok");
    let output = frontend.ram.allocate(16);
    queue.submit(&[Buffer::readable(input, 2), Buffer::writable(output, 16)]);
    thread::sleep(device_support::SETTLE);
    assert_eq!(queue.used_index(), 0);

    frontend.set_vring_enabled(&queue, true);
    assert_eq!(queue.wait_for_used(1), [(0, 2)]);
    frontend.disconnect().unwrap();
}

#[test]
fn without_protocol_features_rings_start_enabled() {
    let frontend = Frontend::start(reversing_handler(), DeviceConfig::default());
    let features = FEATURES & !(1 << 30);
    assert_eq!(
        frontend.send_acked(SET_FEATURES, &features.to_ne_bytes(), &[]),
        0
    );
    frontend.set_memory_table();
    let mut queue = TestQueue::new(&frontend.ram, 1);
    frontend.configure_ring(&queue, 0);

    let input = frontend.ram.store(b"ok");
    let output = frontend.ram.allocate(16);
    queue.submit(&[Buffer::readable(input, 2), Buffer::writable(output, 16)]);
    assert_eq!(queue.wait_for_used(1), [(0, 2)]);
    frontend.disconnect().unwrap();
}

#[test]
fn indirect_chains_are_rejected_when_the_feature_was_not_acknowledged() {
    let frontend = Frontend::start(reversing_handler(), DeviceConfig::default());
    let features = FEATURES & !(1 << 28);
    assert_eq!(
        frontend.send_acked(SET_FEATURES, &features.to_ne_bytes(), &[]),
        0
    );
    frontend.set_memory_table();
    let mut queue = TestQueue::new(&frontend.ram, 1);
    frontend.start_ring(&queue, 0);

    let table = frontend.ram.allocate(16);
    frontend
        .ram
        .write_descriptor(queue.table, 0, table, 16, device_support::INDIRECT, 0);
    queue.publish(0);
    queue.kick();
    assert_eq!(queue.wait_for_used(1), [(0, 0)]);
    frontend.disconnect().unwrap();
}

#[test]
fn a_new_call_descriptor_takes_over_as_soon_as_it_is_acknowledged() {
    let frontend = Frontend::negotiated(reversing_handler());
    frontend.set_memory_table();
    let mut queue = TestQueue::new(&frontend.ram, 1);
    frontend.start_ring(&queue, 0);

    let (reader, writer) = std::io::pipe().unwrap();
    let reader: OwnedFd = reader.into();
    let writer: OwnedFd = writer.into();
    let value = 1u64.to_ne_bytes();
    assert_eq!(
        frontend.send_acked(SET_VRING_CALL, &value, &[writer.as_fd()]),
        0
    );

    let input = frontend.ram.store(b"ok");
    let output = frontend.ram.allocate(16);
    queue.submit(&[Buffer::readable(input, 2), Buffer::writable(output, 16)]);
    wait_for_call_on(&reader);
    assert_eq!(queue.used_index(), 1);
    assert!(!queue.has_pending_call());

    // Without a descriptor there are no notifications at all.
    let none = (1u64 | VRING_NO_FD).to_ne_bytes();
    assert_eq!(frontend.send_acked(SET_VRING_CALL, &none, &[]), 0);
    queue.submit(&[Buffer::readable(input, 2), Buffer::writable(output, 16)]);
    queue.wait_for_used_index(2);
    assert_eq!(frontend.stop_ring(&queue), 2);
    assert!(!device_support::has_pending(&reader));
    frontend.disconnect().unwrap();
}

#[test]
fn a_full_call_pipe_or_a_closed_one_does_not_get_in_the_way() {
    let frontend = Frontend::negotiated(reversing_handler());
    frontend.set_memory_table();
    let mut queue = TestQueue::new(&frontend.ram, 1);
    frontend.start_ring(&queue, 0);

    let (reader, writer) = std::io::pipe().unwrap();
    let writer: OwnedFd = writer.into();
    assert_eq!(
        frontend.send_acked(SET_VRING_CALL, &1u64.to_ne_bytes(), &[writer.as_fd()]),
        0
    );
    nix::fcntl::fcntl(
        &writer,
        nix::fcntl::FcntlArg::F_SETFL(nix::fcntl::OFlag::O_NONBLOCK),
    )
    .unwrap();
    let filler = [0u8; 4096];
    while nix::unistd::write(&writer, &filler).is_ok() {}

    let input = frontend.ram.store(b"ok");
    let output = frontend.ram.allocate(16);
    let chain = [Buffer::readable(input, 2), Buffer::writable(output, 16)];
    queue.submit(&chain);
    queue.wait_for_used_index(1);

    drop(reader);
    queue.submit(&chain);
    queue.wait_for_used_index(2);
    assert_eq!(frontend.stop_ring(&queue), 2);
    frontend.disconnect().unwrap();
}

#[test]
fn a_kick_pipe_whose_writer_closed_does_not_spin_or_block_stopping() {
    let frontend = Frontend::negotiated(reversing_handler());
    frontend.set_memory_table();
    let queue = TestQueue::new(&frontend.ram, 1);
    let (reader, writer) = std::io::pipe().unwrap();
    frontend.start_ring(&queue, 0);
    assert_eq!(frontend.stop_ring(&queue), 0);

    let reader: OwnedFd = reader.into();
    drop(writer);
    frontend.set_vring_addresses(&queue);
    assert_eq!(
        frontend.send_acked(
            device_support::SET_VRING_KICK,
            &1u64.to_ne_bytes(),
            &[reader.as_fd()],
        ),
        0
    );
    thread::sleep(device_support::SETTLE);
    assert_eq!(frontend.stop_ring(&queue), 0);
    frontend.disconnect().unwrap();
}

#[test]
fn the_error_descriptor_is_accepted_and_never_written() {
    let frontend = Frontend::negotiated(reversing_handler());
    // QEMU sends the read end of its pipe here on macOS.
    let (reader, _writer) = std::io::pipe().unwrap();
    let reader: OwnedFd = reader.into();
    assert_eq!(
        frontend.send_acked(SET_VRING_ERR, &0u64.to_ne_bytes(), &[reader.as_fd()]),
        0
    );
    let none = VRING_NO_FD.to_ne_bytes();
    assert_eq!(frontend.send_acked(SET_VRING_ERR, &none, &[]), 0);
    frontend.disconnect().unwrap();
}

#[test]
fn every_request_counts_exactly_once_under_load() {
    let handled = Arc::new(AtomicUsize::new(0));
    let handler = {
        let handled = Arc::clone(&handled);
        FnHandler(
            move |request: &mut dyn RequestBody, reply: &mut dyn ReplyBody| {
                let mut bytes = [0u8; 4];
                request.read_exact(&mut bytes).unwrap();
                reply.write_all(&bytes).unwrap();
                handled.fetch_add(1, Ordering::Relaxed);
                true
            },
        )
    };
    let frontend = Frontend::negotiated(Arc::new(handler));
    frontend.set_memory_table();
    let mut queue = TestQueue::new(&frontend.ram, 1);
    frontend.start_ring(&queue, 0);

    let input = frontend.ram.store(b"load");
    let output = frontend.ram.allocate(16);
    let mut total = 0;
    for _ in 0..200 {
        for _ in 0..8 {
            let head = queue.add_chain(&[Buffer::readable(input, 4), Buffer::writable(output, 4)]);
            queue.publish(head);
        }
        queue.kick();
        for (_, len) in queue.wait_for_used(8) {
            assert_eq!(len, 4);
        }
        total += 8;
    }
    assert_eq!(handled.load(Ordering::Relaxed), total);
    assert_eq!(frontend.stop_ring(&queue) as usize, total);
    frontend.disconnect().unwrap();
}
