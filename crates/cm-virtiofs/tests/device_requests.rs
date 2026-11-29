//! How chains reach the handler and how their results get back to the guest.

#![allow(clippy::unwrap_used)]

mod device_support;

use std::os::fd::{AsFd, BorrowedFd};
use std::os::unix::fs::FileExt;
use std::sync::{Arc, Mutex};
use std::thread;

use cm_virtiofs::vhost_user::DeviceConfig;
use cm_virtiofs::{ReplyBody, RequestBody};
use device_support::{
    Buffer, FnHandler, Frontend, Gate, INDIRECT, NEXT, NO_INTERRUPT, SETTLE, TestQueue, WRITE,
    gated_handler, reversing_handler,
};

fn run_one_chain_on(index: u32) {
    let frontend = Frontend::negotiated(reversing_handler());
    frontend.set_memory_table();
    let mut queue = TestQueue::new(&frontend.ram, index);
    frontend.start_ring(&queue, 0);

    let input = frontend.ram.store(b"abcdef");
    let output = frontend.ram.allocate(16);
    let head = queue.submit(&[
        Buffer::readable(input, 2),
        Buffer::readable(input + 2, 4),
        Buffer::writable(output, 4),
        Buffer::writable(output + 8, 8),
    ]);

    assert_eq!(queue.wait_for_used(1), [(u32::from(head), 6)]);
    assert_eq!(frontend.ram.read(output, 4), b"fedc");
    assert_eq!(frontend.ram.read(output + 8, 2), b"ba");
    frontend.disconnect().unwrap();
}

#[test]
fn a_chain_on_the_request_queue_reaches_the_handler_and_the_used_ring() {
    run_one_chain_on(1);
}

#[test]
fn a_chain_on_the_hiprio_queue_reaches_the_handler_and_the_used_ring() {
    run_one_chain_on(0);
}

#[test]
fn hiprio_requests_run_in_order_on_one_thread() {
    let seen = Arc::new(Mutex::new(Vec::new()));
    let handler = {
        let seen = Arc::clone(&seen);
        FnHandler(
            move |request: &mut dyn RequestBody, _: &mut dyn ReplyBody| {
                let mut number = [0u8];
                request.read_exact(&mut number).unwrap();
                seen.lock()
                    .unwrap()
                    .push((number[0], thread::current().id()));
                false
            },
        )
    };
    let frontend = Frontend::negotiated(Arc::new(handler));
    frontend.set_memory_table();
    let mut queue = TestQueue::new(&frontend.ram, 0);
    frontend.start_ring(&queue, 0);

    for number in 0..10u8 {
        let input = frontend.ram.store(&[number]);
        let head = queue.add_chain(&[Buffer::readable(input, 1)]);
        queue.publish(head);
    }
    queue.kick();
    let finished = queue.wait_for_used(10);
    assert!(finished.iter().all(|(_, len)| *len == 0));

    let seen = seen.lock().unwrap();
    let numbers: Vec<u8> = seen.iter().map(|(number, _)| *number).collect();
    assert_eq!(numbers, (0..10).collect::<Vec<_>>());
    assert!(seen.iter().all(|(_, thread)| *thread == seen[0].1));
}

#[test]
fn request_chains_run_concurrently_up_to_the_worker_limit_and_the_rest_stay_in_the_ring() {
    let gate = Arc::new(Gate::default());
    let config = DeviceConfig {
        queue_size: 16,
        workers: 2,
    };
    let frontend = Frontend::start(gated_handler(&gate), config);
    frontend.negotiate();
    frontend.set_memory_table();
    let mut queue = TestQueue::new(&frontend.ram, 1);
    frontend.start_ring(&queue, 0);

    for _ in 0..6 {
        let input = frontend.ram.store(&[0]);
        let head = queue.add_chain(&[Buffer::readable(input, 1)]);
        queue.publish(head);
    }
    queue.kick();
    gate.expect_entered(2);
    assert!(!gate.wait_entered(3, SETTLE));

    // Stopping now reveals how many chains were taken from the ring: only those two.
    frontend.send(
        device_support::GET_VRING_BASE,
        &device_support::vring_state(1, 0),
        &[],
    );
    assert!(!gate.wait_entered(3, SETTLE));
    gate.open();
    assert_eq!(frontend.read_stop_reply(&queue), 2);
    assert_eq!(queue.used_index(), 2);
    assert_eq!(gate.entered(), 2);
    assert_eq!(gate.most_inside(), 2);
    frontend.disconnect().unwrap();
}

#[test]
fn all_chains_finish_once_workers_free_up() {
    let gate = Arc::new(Gate::default());
    let config = DeviceConfig {
        queue_size: 16,
        workers: 3,
    };
    let frontend = Frontend::start(gated_handler(&gate), config);
    frontend.negotiate();
    frontend.set_memory_table();
    let mut queue = TestQueue::new(&frontend.ram, 1);
    frontend.start_ring(&queue, 0);

    for _ in 0..16 {
        let input = frontend.ram.store(&[0]);
        let head = queue.add_chain(&[Buffer::readable(input, 1)]);
        queue.publish(head);
    }
    queue.kick();
    gate.expect_entered(3);
    assert_eq!(gate.most_inside(), 3);
    gate.open();
    queue.wait_for_used(16);
    assert_eq!(gate.entered(), 16);
    assert!(gate.most_inside() <= 3);
    frontend.disconnect().unwrap();
}

#[test]
fn follows_an_indirect_table() {
    let frontend = Frontend::negotiated(reversing_handler());
    frontend.set_memory_table();
    let mut queue = TestQueue::new(&frontend.ram, 1);
    frontend.start_ring(&queue, 0);

    let ram = &frontend.ram;
    let input = ram.store(b"xyz");
    let output = ram.allocate(16);
    let table = ram.allocate(3 * 16);
    ram.write_descriptor(table, 0, input, 1, NEXT, 1);
    ram.write_descriptor(table, 1, input + 1, 2, NEXT, 2);
    ram.write_descriptor(table, 2, output, 16, WRITE, 0);
    ram.write_descriptor(queue.table, 0, table, 3 * 16, INDIRECT, 0);
    queue.publish(0);
    queue.kick();

    assert_eq!(queue.wait_for_used(1), [(0, 3)]);
    assert_eq!(ram.read(output, 3), b"zyx");
    frontend.disconnect().unwrap();
}

#[test]
fn an_invalid_chain_gets_length_zero_and_the_queue_keeps_working() {
    let frontend = Frontend::negotiated(reversing_handler());
    frontend.set_memory_table();
    let mut queue = TestQueue::new(&frontend.ram, 1);
    frontend.start_ring(&queue, 0);
    let ram = &frontend.ram;
    let input = ram.store(b"ok");
    let output = ram.allocate(16);

    // A `next` loop.
    ram.write_descriptor(queue.table, 0, input, 2, NEXT, 1);
    ram.write_descriptor(queue.table, 1, input, 2, NEXT, 0);
    queue.publish(0);
    // A buffer outside guest memory.
    ram.write_descriptor(queue.table, 2, 0x10, 2, 0, 0);
    queue.publish(2);
    // A chain over the size limit.
    ram.write_descriptor(queue.table, 3, input, 3 * 1024 * 1024, 0, 0);
    queue.publish(3);
    // A readable descriptor after a writable one.
    ram.write_descriptor(queue.table, 4, output, 2, WRITE | NEXT, 5);
    ram.write_descriptor(queue.table, 5, input, 2, 0, 0);
    queue.publish(4);
    // A nested indirect table.
    let table = ram.allocate(16);
    ram.write_descriptor(table, 0, table, 16, INDIRECT, 0);
    ram.write_descriptor(queue.table, 6, table, 16, INDIRECT, 0);
    queue.publish(6);
    // Then a valid chain.
    ram.write_descriptor(queue.table, 7, input, 2, NEXT, 8);
    ram.write_descriptor(queue.table, 8, output, 16, WRITE, 0);
    queue.publish(7);
    queue.kick();

    let finished = queue.wait_for_used(6);
    let mut invalid = finished[..5].to_vec();
    invalid.sort_unstable();
    assert_eq!(invalid, [(0, 0), (2, 0), (3, 0), (4, 0), (6, 0)]);
    assert_eq!(finished[5], (7, 2));
    assert_eq!(ram.read(output, 2), b"ko");
    frontend.disconnect().unwrap();
}

#[test]
fn a_broken_avail_index_stops_the_queue_but_not_the_connection() {
    let frontend = Frontend::negotiated(reversing_handler());
    frontend.set_memory_table();
    let mut queue = TestQueue::new(&frontend.ram, 1);
    frontend.start_ring(&queue, 0);

    queue.set_avail_index(queue.size + 1);
    queue.kick();
    std::thread::sleep(SETTLE);
    assert_eq!(queue.used_index(), 0);

    // The connection is alive, and a reset brings the queue back.
    assert_eq!(frontend.stop_ring(&queue), 0);
    queue.reset_ring();
    frontend.start_ring(&queue, 0);
    let input = frontend.ram.store(b"ok");
    let output = frontend.ram.allocate(16);
    queue.submit(&[Buffer::readable(input, 2), Buffer::writable(output, 16)]);
    assert_eq!(queue.wait_for_used(1), [(0, 2)]);
    frontend.disconnect().unwrap();
}

#[test]
fn a_head_outside_the_queue_stops_the_queue() {
    let frontend = Frontend::negotiated(reversing_handler());
    frontend.set_memory_table();
    let mut queue = TestQueue::new(&frontend.ram, 1);
    frontend.start_ring(&queue, 0);

    queue.publish(queue.size);
    queue.kick();
    std::thread::sleep(SETTLE);
    assert_eq!(queue.used_index(), 0);
    assert_eq!(frontend.stop_ring(&queue), 0);
    frontend.disconnect().unwrap();
}

#[test]
fn rings_outside_guest_memory_stop_only_that_queue() {
    let frontend = Frontend::negotiated(reversing_handler());
    frontend.set_memory_table();
    let mut broken = TestQueue::new(&frontend.ram, 0);
    broken.used = device_support::GUEST_BASE + device_support::RAM_SIZE - 8;
    frontend.start_ring(&broken, 0);

    let mut queue = TestQueue::new(&frontend.ram, 1);
    frontend.start_ring(&queue, 0);
    let input = frontend.ram.store(b"ok");
    let output = frontend.ram.allocate(16);
    queue.submit(&[Buffer::readable(input, 2), Buffer::writable(output, 16)]);
    assert_eq!(queue.wait_for_used(1), [(0, 2)]);
    assert_eq!(frontend.stop_ring(&broken), 0);
    frontend.disconnect().unwrap();
}

#[test]
fn no_interrupt_suppresses_the_call_but_not_the_used_ring() {
    let frontend = Frontend::negotiated(reversing_handler());
    frontend.set_memory_table();
    let mut queue = TestQueue::new(&frontend.ram, 1);
    frontend.start_ring(&queue, 0);
    let input = frontend.ram.store(b"ok");
    let output = frontend.ram.allocate(16);

    queue.set_avail_flags(NO_INTERRUPT);
    let head = queue.submit(&[Buffer::readable(input, 2), Buffer::writable(output, 16)]);
    queue.wait_for_used_index(1);
    // Stopping waits for the chain to finish completely, so any call has been made by now.
    assert_eq!(frontend.stop_ring(&queue), 1);
    assert_eq!(queue.used_entry(0), (u32::from(head), 2));
    assert!(!queue.has_pending_call());
    frontend.disconnect().unwrap();
}

#[test]
fn a_handler_without_a_reply_reports_length_zero() {
    let handler = FnHandler(|_: &mut dyn RequestBody, reply: &mut dyn ReplyBody| {
        reply.write_all(b"ignored").unwrap();
        false
    });
    let frontend = Frontend::negotiated(Arc::new(handler));
    frontend.set_memory_table();
    let mut queue = TestQueue::new(&frontend.ram, 1);
    frontend.start_ring(&queue, 0);
    let output = frontend.ram.allocate(16);
    queue.submit(&[Buffer::writable(output, 16)]);
    assert_eq!(queue.wait_for_used(1), [(0, 0)]);
    frontend.disconnect().unwrap();
}

#[test]
fn a_panicking_handler_fails_only_its_chain() {
    let handler = FnHandler(|request: &mut dyn RequestBody, _: &mut dyn ReplyBody| {
        assert_ne!(
            request.remaining(),
            13,
            "deliberate panic in a test handler"
        );
        true
    });
    let frontend = Frontend::negotiated(Arc::new(handler));
    frontend.set_memory_table();
    for index in [0, 1] {
        let mut queue = TestQueue::new(&frontend.ram, index);
        frontend.start_ring(&queue, 0);
        let input = frontend.ram.allocate(16);
        queue.submit(&[Buffer::readable(input, 13)]);
        assert_eq!(queue.wait_for_used(1), [(0, 0)]);
        queue.submit(&[Buffer::readable(input, 14)]);
        assert_eq!(queue.wait_for_used(1), [(1, 0)]);
    }
    frontend.disconnect().unwrap();
}

#[test]
fn file_io_goes_straight_between_files_and_guest_memory() {
    let source = Arc::new(tempfile::tempfile().unwrap());
    source.write_all_at(b"file contents", 0).unwrap();
    let target = Arc::new(tempfile::tempfile().unwrap());
    let handler = {
        let source = Arc::clone(&source);
        let target = Arc::clone(&target);
        FnHandler(
            move |request: &mut dyn RequestBody, reply: &mut dyn ReplyBody| {
                let file: BorrowedFd<'_> = target.as_fd();
                let remaining = request.remaining();
                assert_eq!(
                    request.write_to_file(file, 4, remaining).unwrap(),
                    remaining
                );
                reply.write_all(&[0; 2]).unwrap();
                let read = reply.read_from_file(source.as_fd(), 5, 100).unwrap();
                reply.write_at(0, &(read as u16).to_le_bytes()).unwrap();
                true
            },
        )
    };
    let frontend = Frontend::negotiated(Arc::new(handler));
    frontend.set_memory_table();
    let mut queue = TestQueue::new(&frontend.ram, 1);
    frontend.start_ring(&queue, 0);

    let ram = &frontend.ram;
    let input = ram.store(b"written");
    let output = ram.allocate(32);
    queue.submit(&[
        Buffer::readable(input, 3),
        Buffer::readable(input + 3, 4),
        Buffer::writable(output, 5),
        Buffer::writable(output + 16, 16),
    ]);

    assert_eq!(queue.wait_for_used(1), [(0, 10)]);
    let mut written = [0u8; 7];
    target.read_exact_at(&mut written, 4).unwrap();
    assert_eq!(&written, b"written");
    assert_eq!(ram.read(output, 5), b"\x08\0con");
    assert_eq!(ram.read(output + 16, 5), b"tents");
    frontend.disconnect().unwrap();
}
