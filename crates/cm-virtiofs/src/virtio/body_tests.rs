use std::fs::File;
use std::os::fd::AsFd;
use std::os::unix::fs::FileExt;

use super::*;
use crate::virtio::chain::DescriptorChain;
use crate::virtio::test_ring::{DATA, NEXT, TestRing, WRITE};

const BUFFER_A: u64 = DATA;
const BUFFER_B: u64 = DATA + 0x1000;
const BUFFER_C: u64 = DATA + 0x2000;

/// A chain with readable buffers of 4 and 6 bytes and writable ones of 5 and 7.
fn chain(ring: &TestRing) -> DescriptorChain {
    ring.set_descriptor(0, BUFFER_A, 4, NEXT, 1);
    ring.set_descriptor(1, BUFFER_B, 6, NEXT, 2);
    ring.set_descriptor(2, BUFFER_C, 5, WRITE | NEXT, 3);
    ring.set_descriptor(3, BUFFER_C + 0x100, 7, WRITE, 0);
    ring.write_memory(BUFFER_A, b"abcd");
    ring.write_memory(BUFFER_B, b"efghij");
    ring.parse(0, true).unwrap()
}

fn temp_file(contents: &[u8]) -> File {
    let file = tempfile::tempfile().unwrap();
    file.write_all_at(contents, 0).unwrap();
    file
}

#[test]
fn request_reads_across_descriptors_and_remembers_its_position() {
    let ring = TestRing::new(8);
    let chain = chain(&ring);
    let mut request = GuestRequestBody::new(ring.memory(), chain.readable);
    assert_eq!(request.remaining(), 10);

    let mut first = [0u8; 3];
    request.read_exact(&mut first).unwrap();
    assert_eq!(&first, b"abc");
    assert_eq!(request.remaining(), 7);

    let mut second = [0u8; 7];
    request.read_exact(&mut second).unwrap();
    assert_eq!(&second, b"defghij");
    assert_eq!(request.remaining(), 0);
}

#[test]
fn request_rejects_reading_past_the_end_without_moving() {
    let ring = TestRing::new(8);
    let chain = chain(&ring);
    let mut request = GuestRequestBody::new(ring.memory(), chain.readable);
    let mut too_long = [0u8; 11];
    let error = request.read_exact(&mut too_long).unwrap_err();
    assert_eq!(error.kind(), io::ErrorKind::UnexpectedEof);
    assert_eq!(request.remaining(), 10);
}

#[test]
fn request_writes_to_a_file_from_its_position_and_clamps_the_length() {
    let ring = TestRing::new(8);
    let chain = chain(&ring);
    let mut request = GuestRequestBody::new(ring.memory(), chain.readable);
    request.read_exact(&mut [0u8; 2]).unwrap();

    let file = temp_file(b"");
    assert_eq!(request.write_to_file(file.as_fd(), 100, 3).unwrap(), 3);
    assert_eq!(request.write_to_file(file.as_fd(), 103, 1000).unwrap(), 5);
    assert_eq!(request.remaining(), 0);
    assert_eq!(request.write_to_file(file.as_fd(), 200, 1).unwrap(), 0);

    let mut contents = [0u8; 8];
    file.read_exact_at(&mut contents, 100).unwrap();
    assert_eq!(&contents, b"cdefghij");
}

#[test]
fn request_reports_a_file_error_and_keeps_its_position() {
    let ring = TestRing::new(8);
    let chain = chain(&ring);
    let mut request = GuestRequestBody::new(ring.memory(), chain.readable);
    let path = tempfile::NamedTempFile::new().unwrap();
    let read_only = File::open(path.path()).unwrap();
    assert!(request.write_to_file(read_only.as_fd(), 0, 4).is_err());
    assert_eq!(request.remaining(), 10);
}

#[test]
fn request_rejects_an_offset_past_the_file_offset_range() {
    let ring = TestRing::new(8);
    let chain = chain(&ring);
    let mut request = GuestRequestBody::new(ring.memory(), chain.readable);
    let file = temp_file(b"");
    let error = request
        .write_to_file(file.as_fd(), u64::MAX, 4)
        .unwrap_err();
    assert_eq!(error.kind(), io::ErrorKind::InvalidInput);
    assert_eq!(request.remaining(), 10);
}

#[test]
fn reply_writes_across_descriptors_and_tracks_the_furthest_byte() {
    let ring = TestRing::new(8);
    let chain = chain(&ring);
    let mut reply = GuestReplyBody::new(ring.memory(), chain.writable);
    assert_eq!(reply.capacity(), 12);
    assert_eq!(reply.written(), 0);

    reply.write_all(b"1234567").unwrap();
    assert_eq!(reply.written(), 7);
    assert_eq!(ring.read_memory(BUFFER_C, 5), b"12345");
    assert_eq!(ring.read_memory(BUFFER_C + 0x100, 2), b"67");

    reply.write_at(3, b"XYZ").unwrap();
    assert_eq!(reply.written(), 7);
    assert_eq!(ring.read_memory(BUFFER_C, 5), b"123XY");
    assert_eq!(ring.read_memory(BUFFER_C + 0x100, 2), b"Z7");

    reply.write_all(b"890").unwrap();
    assert_eq!(reply.written(), 10);
    assert_eq!(ring.read_memory(BUFFER_C + 0x100, 5), b"Z7890");
}

#[test]
fn reply_rejects_writes_past_its_capacity_without_changing_anything() {
    let ring = TestRing::new(8);
    let chain = chain(&ring);
    let mut reply = GuestReplyBody::new(ring.memory(), chain.writable);
    reply.write_all(b"12").unwrap();
    let too_long = [b'!'; 11];
    assert_eq!(
        reply.write_all(&too_long).unwrap_err().kind(),
        io::ErrorKind::WriteZero
    );
    assert_eq!(
        reply.write_at(12, b"!").unwrap_err().kind(),
        io::ErrorKind::WriteZero
    );
    assert_eq!(
        reply.write_at(usize::MAX, b"!").unwrap_err().kind(),
        io::ErrorKind::WriteZero
    );
    assert_eq!(reply.written(), 2);
    assert_eq!(ring.read_memory(BUFFER_C, 3), b"12\0");
}

#[test]
fn reply_write_at_can_reach_past_the_furthest_byte() {
    let ring = TestRing::new(8);
    let chain = chain(&ring);
    let mut reply = GuestReplyBody::new(ring.memory(), chain.writable);
    reply.write_at(4, b"ab").unwrap();
    assert_eq!(reply.written(), 6);
    reply.write_all(b"c").unwrap();
    assert_eq!(reply.written(), 7);
    assert_eq!(ring.read_memory(BUFFER_C + 0x100, 2), b"bc");
}

#[test]
fn reply_reads_from_a_file_after_a_reserved_header() {
    let ring = TestRing::new(8);
    let chain = chain(&ring);
    let mut reply = GuestReplyBody::new(ring.memory(), chain.writable);
    reply.write_all(&[0u8; 2]).unwrap();

    let file = temp_file(b"0123456789");
    assert_eq!(reply.read_from_file(file.as_fd(), 3, 5).unwrap(), 5);
    assert_eq!(reply.written(), 7);
    assert_eq!(ring.read_memory(BUFFER_C, 5), b"\x00\x00345");
    assert_eq!(ring.read_memory(BUFFER_C + 0x100, 2), b"67");

    reply.write_at(0, b"HH").unwrap();
    assert_eq!(reply.written(), 7);
    assert_eq!(ring.read_memory(BUFFER_C, 2), b"HH");
}

#[test]
fn reply_stops_at_end_of_file_and_at_its_capacity() {
    let ring = TestRing::new(8);
    let chain = chain(&ring);
    let mut reply = GuestReplyBody::new(ring.memory(), chain.writable);

    let file = temp_file(b"short");
    assert_eq!(reply.read_from_file(file.as_fd(), 2, 100).unwrap(), 3);
    assert_eq!(reply.written(), 3);
    assert_eq!(reply.read_from_file(file.as_fd(), 100, 4).unwrap(), 0);

    let long = temp_file(&[b'x'; 64]);
    assert_eq!(reply.read_from_file(long.as_fd(), 0, 64).unwrap(), 9);
    assert_eq!(reply.written(), 12);
    assert_eq!(reply.read_from_file(long.as_fd(), 0, 64).unwrap(), 0);
}

#[test]
fn file_io_handles_more_segments_than_one_system_call_takes() {
    let ring = TestRing::new(2048);
    for index in 0..2048u16 {
        let flags = if index == 2047 { WRITE } else { WRITE | NEXT };
        ring.set_descriptor(index, DATA + u64::from(index), 1, flags, index + 1);
    }
    let writable = ring.parse(0, true).unwrap().writable;
    let mut reply = GuestReplyBody::new(ring.memory(), writable);

    let contents: Vec<u8> = (0..2048u32).map(|value| value as u8).collect();
    let file = temp_file(&contents);
    assert_eq!(reply.read_from_file(file.as_fd(), 0, 2048).unwrap(), 2048);
    assert_eq!(ring.read_memory(DATA, 2048), contents);

    for index in 0..2048u16 {
        let flags = if index == 2047 { 0 } else { NEXT };
        ring.set_descriptor(index, DATA + u64::from(index), 1, flags, index + 1);
    }
    let readable = ring.parse(0, true).unwrap().readable;
    let mut request = GuestRequestBody::new(ring.memory(), readable);
    let target = temp_file(b"");
    assert_eq!(
        request.write_to_file(target.as_fd(), 0, 2048).unwrap(),
        2048
    );
    let mut copied = vec![0u8; 2048];
    target.read_exact_at(&mut copied, 0).unwrap();
    assert_eq!(copied, contents);
}

#[test]
fn transfer_retries_short_and_interrupted_steps_and_holds_back_a_late_error() {
    let mut steps = vec![
        Ok(2),
        Err(io::Error::from(io::ErrorKind::Interrupted)),
        Ok(3),
        Err(io::Error::other("disk full")),
    ]
    .into_iter();
    let mut offsets = Vec::new();
    let moved = transfer_all(8, 10, |done, offset| {
        offsets.push((done, offset));
        steps.next().unwrap()
    })
    .unwrap();
    assert_eq!(moved, 5);
    assert_eq!(offsets, [(0, 10), (2, 12), (2, 12), (5, 15)]);

    let error = transfer_all(8, 0, |_, _| Err(io::Error::other("disk full"))).unwrap_err();
    assert_eq!(error.to_string(), "disk full");
}
