//! A frontend that breaks the protocol loses the connection: `serve` ends with an error.

#![allow(clippy::unwrap_used)]

mod device_support;

use std::io::{self, Write};
use std::net::Shutdown;
use std::os::fd::{AsFd, BorrowedFd, OwnedFd};

use device_support::{
    FEATURES, Frontend, GET_FEATURES, GET_VRING_BASE, GUEST_BASE, NEED_REPLY, PROTOCOL_FEATURES,
    RAM_SIZE, REPLY, SET_FEATURES, SET_MEM_TABLE, SET_PROTOCOL_FEATURES, SET_VRING_ADDR,
    SET_VRING_BASE, SET_VRING_CALL, SET_VRING_ENABLE, SET_VRING_ERR, SET_VRING_KICK, SET_VRING_NUM,
    USER_BASE, VERSION, VRING_NO_FD, memory_table_payload, reversing_handler, vring_state,
};

fn frontend() -> Frontend {
    Frontend::negotiated(reversing_handler())
}

fn expect_rejected(mut frontend: Frontend) {
    let error = frontend.join_server().unwrap_err();
    assert_eq!(error.kind(), io::ErrorKind::InvalidData, "{error}");
}

fn rejects(request: u32, payload: &[u8], fds: &[BorrowedFd<'_>]) {
    let frontend = frontend();
    frontend.send(request, payload, fds);
    expect_rejected(frontend);
}

fn pipe_reader() -> OwnedFd {
    std::io::pipe().unwrap().0.into()
}

#[test]
fn rejects_other_protocol_versions() {
    let frontend = frontend();
    frontend.send_raw(GET_FEATURES, 2, &[], &[]);
    expect_rejected(frontend);
}

#[test]
fn rejects_a_message_marked_as_a_reply() {
    let frontend = frontend();
    frontend.send_raw(GET_FEATURES, VERSION | REPLY, &[], &[]);
    expect_rejected(frontend);
}

#[test]
fn rejects_unknown_flags() {
    let frontend = frontend();
    frontend.send_raw(GET_FEATURES, VERSION | (1 << 8), &[], &[]);
    expect_rejected(frontend);
}

#[test]
fn rejects_an_oversized_payload_without_reading_it() {
    let frontend = frontend();
    let mut header = Vec::new();
    header.extend_from_slice(&GET_FEATURES.to_ne_bytes());
    header.extend_from_slice(&VERSION.to_ne_bytes());
    header.extend_from_slice(&u32::MAX.to_ne_bytes());
    (&frontend.socket).write_all(&header).unwrap();
    expect_rejected(frontend);
}

#[test]
fn rejects_a_header_cut_short() {
    let frontend = frontend();
    (&frontend.socket).write_all(&[1, 0, 0]).unwrap();
    frontend.socket.shutdown(Shutdown::Write).unwrap();
    expect_rejected(frontend);
}

#[test]
fn rejects_a_payload_cut_short() {
    let frontend = frontend();
    let mut message = Vec::new();
    message.extend_from_slice(&SET_FEATURES.to_ne_bytes());
    message.extend_from_slice(&VERSION.to_ne_bytes());
    message.extend_from_slice(&8u32.to_ne_bytes());
    message.extend_from_slice(&[0; 4]);
    (&frontend.socket).write_all(&message).unwrap();
    frontend.socket.shutdown(Shutdown::Write).unwrap();
    expect_rejected(frontend);
}

#[test]
fn rejects_payloads_of_the_wrong_size() {
    rejects(GET_FEATURES, &[0; 8], &[]);
    rejects(SET_FEATURES, &[0; 4], &[]);
    rejects(SET_VRING_NUM, &[0; 4], &[]);
    rejects(SET_VRING_ADDR, &[0; 39], &[]);
    rejects(SET_VRING_KICK, &[0; 4], &[]);
    rejects(SET_MEM_TABLE, &[0; 4], &[]);
}

#[test]
fn rejects_features_that_were_not_offered() {
    rejects(SET_FEATURES, &(FEATURES | 1).to_ne_bytes(), &[]);
    rejects(SET_FEATURES, &(1u64 << 29).to_ne_bytes(), &[]);
    let protocol = PROTOCOL_FEATURES | (1 << 5);
    rejects(SET_PROTOCOL_FEATURES, &protocol.to_ne_bytes(), &[]);
}

#[test]
fn rejects_queue_indexes_that_do_not_exist() {
    rejects(SET_VRING_NUM, &vring_state(2, 16), &[]);
    rejects(SET_VRING_BASE, &vring_state(9, 0), &[]);
    rejects(GET_VRING_BASE, &vring_state(u32::MAX, 0), &[]);
    rejects(SET_VRING_ENABLE, &vring_state(2, 1), &[]);
    let mut address = vec![0u8; 40];
    address[0] = 2;
    rejects(SET_VRING_ADDR, &address, &[]);
    let reader = pipe_reader();
    rejects(SET_VRING_KICK, &2u64.to_ne_bytes(), &[reader.as_fd()]);
    rejects(SET_VRING_CALL, &2u64.to_ne_bytes(), &[reader.as_fd()]);
    rejects(SET_VRING_ERR, &2u64.to_ne_bytes(), &[reader.as_fd()]);
}

#[test]
fn rejects_vring_values_out_of_range() {
    rejects(SET_VRING_BASE, &vring_state(0, 0x1_0000), &[]);
    rejects(SET_VRING_ENABLE, &vring_state(0, 2), &[]);
    rejects(SET_VRING_KICK, &(1u64 << 9).to_ne_bytes(), &[]);
}

#[test]
fn rejects_dirty_logging_on_a_ring() {
    let mut address = vec![0u8; 40];
    address[4] = 1;
    rejects(SET_VRING_ADDR, &address, &[]);
}

#[test]
fn rejects_mismatched_descriptors_on_vring_files() {
    let reader = pipe_reader();
    let with_fd = 0u64.to_ne_bytes();
    let no_fd = VRING_NO_FD.to_ne_bytes();
    rejects(SET_VRING_KICK, &with_fd, &[]);
    rejects(SET_VRING_CALL, &with_fd, &[]);
    rejects(SET_VRING_ERR, &with_fd, &[]);
    rejects(SET_VRING_CALL, &no_fd, &[reader.as_fd()]);
    rejects(SET_VRING_KICK, &with_fd, &[reader.as_fd(), reader.as_fd()]);
}

#[test]
fn refuses_polling_mode_for_kicks() {
    rejects(SET_VRING_KICK, &VRING_NO_FD.to_ne_bytes(), &[]);
}

#[test]
fn rejects_descriptors_on_messages_that_take_none() {
    let reader = pipe_reader();
    rejects(GET_FEATURES, &[], &[reader.as_fd()]);
    rejects(SET_VRING_NUM, &vring_state(0, 16), &[reader.as_fd()]);
}

#[test]
fn rejects_more_descriptors_than_any_message_can_have() {
    let reader = pipe_reader();
    let many: Vec<BorrowedFd<'_>> = (0..32).map(|_| reader.as_fd()).collect();
    let mut frontend = frontend();
    frontend.send(1000, &[], &many);
    // XNU fails the read itself with ENOBUFS instead of truncating the control data.
    assert!(frontend.join_server().is_err());
}

#[test]
fn rejects_invalid_memory_tables() {
    let frontend_for_ram = frontend();
    let fd = frontend_for_ram.ram.descriptor();
    let fd = fd.as_fd();

    let table = |regions: &[(u64, u64, u64, u64)]| memory_table_payload(regions);
    let good = (GUEST_BASE, RAM_SIZE, USER_BASE, 0);

    rejects(SET_MEM_TABLE, &table(&[]), &[]);
    rejects(SET_MEM_TABLE, &table(&[good]), &[]);
    rejects(SET_MEM_TABLE, &table(&[good]), &[fd, fd]);
    let mut extra_regions = table(&[good]);
    extra_regions[0] = 9;
    rejects(SET_MEM_TABLE, &extra_regions, &[fd]);
    rejects(
        SET_MEM_TABLE,
        &table(&[(GUEST_BASE, 0, USER_BASE, 0)]),
        &[fd],
    );
    rejects(
        SET_MEM_TABLE,
        &table(&[(u64::MAX, RAM_SIZE, USER_BASE, 0)]),
        &[fd],
    );
    rejects(
        SET_MEM_TABLE,
        &table(&[(GUEST_BASE, RAM_SIZE + 1, USER_BASE, 0)]),
        &[fd],
    );
    rejects(
        SET_MEM_TABLE,
        &table(&[(GUEST_BASE, RAM_SIZE, USER_BASE, 1 << 62)]),
        &[fd],
    );
    rejects(
        SET_MEM_TABLE,
        &table(&[good, (GUEST_BASE + 1, 4096, USER_BASE + RAM_SIZE, 0)]),
        &[fd, fd],
    );

    let reader = pipe_reader();
    rejects(SET_MEM_TABLE, &table(&[good]), &[reader.as_fd()]);
    frontend_for_ram.disconnect().unwrap();
}

#[test]
fn a_failure_is_acknowledged_when_the_frontend_is_waiting() {
    let frontend = frontend();
    let value = u64::MAX.to_ne_bytes();
    assert_ne!(frontend.send_acked(SET_FEATURES, &value, &[]), 0);
    expect_rejected(frontend);
}

#[test]
fn an_unknown_message_is_refused_or_ignored_and_the_connection_goes_on() {
    let frontend = frontend();
    assert_ne!(frontend.send_acked(1000, &[1, 2, 3], &[]), 0);

    let reader = pipe_reader();
    frontend.send(1001, &[1, 2, 3], &[reader.as_fd()]);
    assert_eq!(frontend.get_u64(GET_FEATURES), FEATURES);

    frontend.send_raw(1002, VERSION | NEED_REPLY, &[], &[]);
    assert_ne!(device_support::as_u64(&frontend.read_reply(1002)), 0);
    frontend.disconnect().unwrap();
}

#[test]
fn a_clean_disconnect_before_any_message_is_ok() {
    let frontend = Frontend::start(reversing_handler(), Default::default());
    frontend.disconnect().unwrap();
}
