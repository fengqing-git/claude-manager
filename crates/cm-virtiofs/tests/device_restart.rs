//! Stopping, resetting and disconnecting. QEMU does all of these while the guest may still have
//! requests in progress, and EDK2 and Linux each drive the device from scratch.

#![allow(clippy::unwrap_used)]

mod device_support;

use std::io;
use std::os::fd::AsFd;
use std::sync::Arc;
use std::thread;
use std::time::Duration;

use device_support::{
    Buffer, Frontend, GET_VRING_BASE, GUEST_BASE, Gate, RAM_SIZE, RESET_OWNER, SET_MEM_TABLE,
    TestQueue, USER_BASE, gated_handler, memory_table_payload, reversing_handler, vring_state,
};

#[test]
fn get_vring_base_waits_for_chains_in_progress() {
    let gate = Arc::new(Gate::default());
    let frontend = Frontend::negotiated(gated_handler(&gate));
    frontend.set_memory_table();
    let mut queue = TestQueue::new(&frontend.ram, 1);
    frontend.start_ring(&queue, 0);

    let input = frontend.ram.store(b"ok");
    queue.submit(&[Buffer::readable(input, 2)]);
    gate.expect_entered(1);

    frontend.send(GET_VRING_BASE, &vring_state(1, 0), &[]);
    frontend
        .socket
        .set_read_timeout(Some(device_support::SETTLE))
        .unwrap();
    let early = frontend.try_read_reply(GET_VRING_BASE).unwrap_err();
    assert_eq!(early.kind(), io::ErrorKind::WouldBlock);
    assert_eq!(queue.used_index(), 0);

    frontend
        .socket
        .set_read_timeout(Some(Duration::from_secs(10)))
        .unwrap();
    gate.open();
    assert_eq!(frontend.read_stop_reply(&queue), 1);
    assert_eq!(queue.used_index(), 1, "the chain finished before the reply");
    frontend.disconnect().unwrap();
}

#[test]
fn a_stopped_ring_ignores_chains_until_it_is_started_again() {
    let frontend = Frontend::negotiated(reversing_handler());
    frontend.set_memory_table();
    let mut queue = TestQueue::new(&frontend.ram, 1);
    frontend.start_ring(&queue, 0);
    assert_eq!(frontend.stop_ring(&queue), 0);

    let input = frontend.ram.store(b"ok");
    let output = frontend.ram.allocate(16);
    queue.submit(&[Buffer::readable(input, 2), Buffer::writable(output, 16)]);
    thread::sleep(device_support::SETTLE);
    assert_eq!(queue.used_index(), 0);

    frontend.start_ring(&queue, 0);
    assert_eq!(queue.wait_for_used(1), [(0, 2)]);
    frontend.disconnect().unwrap();
}

#[test]
fn a_second_round_after_a_reset_starts_clean() {
    let frontend = Frontend::negotiated(reversing_handler());
    let mut queues = [
        TestQueue::new(&frontend.ram, 0),
        TestQueue::new(&frontend.ram, 1),
    ];

    for round in 0..3 {
        frontend.set_memory_table();
        for queue in &queues {
            frontend.start_ring(queue, 0);
        }
        for queue in &mut queues {
            let input = frontend.ram.store(b"ok");
            let output = frontend.ram.allocate(16);
            let head = queue.submit(&[Buffer::readable(input, 2), Buffer::writable(output, 16)]);
            assert_eq!(queue.wait_for_used(1), [(u32::from(head), 2)], "{round}");
            assert_eq!(frontend.ram.read(output, 2), b"ko");
        }
        for queue in &queues {
            frontend.set_vring_enabled(queue, false);
            assert_eq!(frontend.stop_ring(queue), 1);
        }
        for queue in &mut queues {
            queue.reset_ring();
            queue.renew_pipes();
        }
    }
    frontend.disconnect().unwrap();
}

#[test]
fn a_restart_continues_from_the_base_it_is_given() {
    let frontend = Frontend::negotiated(reversing_handler());
    frontend.set_memory_table();
    let mut queue = TestQueue::new(&frontend.ram, 1);
    frontend.start_ring(&queue, 0);

    let input = frontend.ram.store(b"ok");
    let output = frontend.ram.allocate(16);
    let chain = [Buffer::readable(input, 2), Buffer::writable(output, 16)];
    queue.submit(&chain);
    queue.wait_for_used(1);
    let base = frontend.stop_ring(&queue);
    assert_eq!(base, 1);

    queue.renew_pipes();
    frontend.start_ring(&queue, base as u16);
    queue.submit(&chain);
    assert_eq!(queue.wait_for_used(1), [(2, 2)]);
    assert_eq!(queue.used_index(), 2);
    frontend.disconnect().unwrap();
}

#[test]
fn a_new_memory_table_waits_for_chains_and_rings_keep_running_on_it() {
    let gate = Arc::new(Gate::default());
    let frontend = Frontend::negotiated(gated_handler(&gate));
    frontend.set_memory_table();
    let mut queue = TestQueue::new(&frontend.ram, 1);
    frontend.start_ring(&queue, 0);
    let input = frontend.ram.store(&[1]);
    queue.submit(&[Buffer::readable(input, 1)]);
    gate.expect_entered(1);

    // The same memory, now at a different guest address. The rings' user addresses stay valid.
    const MOVE: u64 = 0x1_0000_0000;
    let fd = frontend.ram.descriptor();
    let table = memory_table_payload(&[(GUEST_BASE + MOVE, RAM_SIZE, USER_BASE, 0)]);
    frontend.send_raw(
        SET_MEM_TABLE,
        device_support::VERSION | device_support::NEED_REPLY,
        &table,
        &[fd.as_fd()],
    );
    frontend
        .socket
        .set_read_timeout(Some(device_support::SETTLE))
        .unwrap();
    let early = frontend.try_read_reply(SET_MEM_TABLE).unwrap_err();
    assert_eq!(early.kind(), io::ErrorKind::WouldBlock);

    frontend
        .socket
        .set_read_timeout(Some(Duration::from_secs(10)))
        .unwrap();
    gate.open();
    assert_eq!(
        device_support::as_u64(&frontend.read_reply(SET_MEM_TABLE)),
        0
    );
    assert_eq!(queue.wait_for_used(1), [(0, 0)]);

    // Old guest addresses no longer resolve, and new ones do.
    queue.submit(&[Buffer::readable(input, 1)]);
    assert_eq!(queue.wait_for_used(1), [(1, 0)]);
    assert_eq!(gate.entered(), 1, "the old address was rejected");
    queue.submit(&[Buffer::readable(input + MOVE, 1)]);
    assert_eq!(queue.wait_for_used(1), [(2, 0)]);
    assert_eq!(gate.entered(), 2);
    frontend.disconnect().unwrap();
}

#[test]
fn reset_owner_stops_rings_without_ending_the_connection() {
    let frontend = Frontend::negotiated(reversing_handler());
    frontend.set_memory_table();
    let mut queue = TestQueue::new(&frontend.ram, 1);
    frontend.start_ring(&queue, 0);
    assert_eq!(frontend.send_acked(RESET_OWNER, &[], &[]), 0);

    let input = frontend.ram.store(b"ok");
    let output = frontend.ram.allocate(16);
    queue.submit(&[Buffer::readable(input, 2), Buffer::writable(output, 16)]);
    thread::sleep(device_support::SETTLE);
    assert_eq!(queue.used_index(), 0);
    frontend.disconnect().unwrap();
}

#[test]
fn disconnecting_waits_for_workers_and_returns_ok() {
    let gate = Arc::new(Gate::default());
    let handler = gated_handler(&gate);
    let frontend = Frontend::negotiated(Arc::clone(&handler));
    frontend.set_memory_table();
    let hiprio = TestQueue::new(&frontend.ram, 0);
    let mut queue = TestQueue::new(&frontend.ram, 1);
    frontend.start_ring(&hiprio, 0);
    frontend.start_ring(&queue, 0);
    let input = frontend.ram.store(&[1]);
    queue.submit(&[Buffer::readable(input, 1)]);
    gate.expect_entered(1);

    frontend.socket.shutdown(std::net::Shutdown::Both).unwrap();
    thread::sleep(device_support::SETTLE);
    assert!(!frontend.has_server_finished());

    gate.open();
    let mut frontend = frontend;
    frontend.join_server().unwrap();
    assert_eq!(
        Arc::strong_count(&handler),
        1,
        "no thread holds the handler any more"
    );
}
