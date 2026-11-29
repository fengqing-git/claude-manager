use proptest::prelude::*;

use super::*;
use crate::channel::PayloadLimit;

/// The longest frame plaintext under the relay's own limit.
fn default_frame_len() -> usize {
    PayloadLimit::DEFAULT.frame_len()
}

fn message(len: usize) -> Zeroizing<Vec<u8>> {
    Zeroizing::new((0..len).map(|index| (index % 251) as u8).collect())
}

/// Sends every queued message through a reassembler, with frame limits taken in turn from
/// `limits`, and returns what came out.
fn transfer(outbox: &mut Outbox, limits: &[usize]) -> Vec<Vec<u8>> {
    let mut reassembler = Reassembler::default();
    let mut received = Vec::new();
    for limit in limits.iter().cycle() {
        let Some(frame) = outbox.next_frame(true, *limit) else {
            break;
        };
        assert!(frame.len() <= *limit);
        if let Some(message) = reassembler.push(&frame).unwrap() {
            received.push(message.to_vec());
        }
    }
    received
}

#[test]
fn a_message_that_fits_goes_whole() {
    let mut outbox = Outbox::default();
    outbox.push(message(default_frame_len() - 1));
    let frame = outbox.next_frame(true, default_frame_len()).unwrap();
    assert_eq!(frame.len(), default_frame_len());
    assert_eq!(frame[0], WHOLE);
    assert!(outbox.next_frame(true, default_frame_len()).is_none());
}

#[test]
fn a_message_one_byte_too_long_to_go_whole_is_split_within_the_limit() {
    let mut outbox = Outbox::default();
    outbox.push(message(default_frame_len()));
    let first = outbox.next_frame(true, default_frame_len()).unwrap();
    assert_eq!((first[0], first.len()), (START, default_frame_len()));
    let rest = outbox.next_frame(true, default_frame_len()).unwrap();
    assert_eq!(rest[0], CONTINUE);
    let sent = default_frame_len() - START_OVERHEAD;
    assert_eq!(&rest[1..], &message(default_frame_len())[sent..]);
    assert!(outbox.next_frame(true, default_frame_len()).is_none());
}

#[test]
fn a_long_message_is_split_and_joined() {
    let mut outbox = Outbox::default();
    let long = message(5 * 1024 * 1024);
    outbox.push(long.clone());
    outbox.push(message(10));
    assert_eq!(outbox.queued_bytes(), long.len() + 10);
    let received = transfer(&mut outbox, &[default_frame_len()]);
    assert_eq!(received, vec![long.to_vec(), message(10).to_vec()]);
    assert_eq!(outbox.queued_bytes(), 0);
}

#[test]
fn control_messages_pass_a_long_message_but_others_wait_for_it() {
    let mut outbox = Outbox::default();
    outbox.push(message(100));
    outbox.push(message(5));
    let first = outbox.next_frame(true, 40).unwrap();
    assert_eq!(first[0], START);
    outbox.push_control(message(3));
    let control = outbox.next_frame(true, 40).unwrap();
    assert_eq!(control.to_vec(), [&[WHOLE][..], &message(3)].concat());
    let next = outbox.next_frame(true, 40).unwrap();
    assert_eq!(next[0], CONTINUE);
}

#[test]
fn messages_wait_until_they_may_be_sent() {
    let mut outbox = Outbox::default();
    outbox.push(message(5));
    outbox.push_control(message(2));
    assert!(outbox.next_frame(false, 40).is_some());
    assert!(outbox.next_frame(false, 40).is_none());
    assert!(outbox.next_frame(true, 40).is_some());
}

#[test]
fn the_reassembler_refuses_frames_out_of_place() {
    let mut reassembler = Reassembler::default();
    assert!(matches!(
        reassembler.push(&[CONTINUE, 1]),
        Err(ChannelError::Protocol(_))
    ));
    assert!(matches!(
        reassembler.push(&[START, 0, 0, 0, 2, 1, 2]),
        Err(ChannelError::Protocol(_))
    ));
    assert!(matches!(
        reassembler.push(&[START, 0, 0, 0, 9]),
        Err(ChannelError::Protocol(_))
    ));
    assert!(reassembler.push(&[START, 0, 0, 0, 3, 1]).unwrap().is_none());
    assert!(matches!(
        reassembler.push(&[START, 0, 0, 0, 3, 1]),
        Err(ChannelError::Protocol(_))
    ));
}

#[test]
fn the_reassembler_refuses_continuations_that_overrun_or_carry_nothing() {
    let mut reassembler = Reassembler::default();
    reassembler.push(&[START, 0, 0, 0, 3, 1]).unwrap();
    assert!(matches!(
        reassembler.push(&[CONTINUE]),
        Err(ChannelError::Protocol(_))
    ));
    let mut reassembler = Reassembler::default();
    reassembler.push(&[START, 0, 0, 0, 3, 1]).unwrap();
    assert!(matches!(
        reassembler.push(&[CONTINUE, 2, 3, 4]),
        Err(ChannelError::Protocol(_))
    ));
}

#[test]
fn the_reassembler_refuses_messages_over_the_limit_before_reserving_memory() {
    let mut reassembler = Reassembler::default();
    let too_long = u32::try_from(MAX_MESSAGE_LEN + 1).unwrap().to_be_bytes();
    let frame = [&[START][..], &too_long, &[0]].concat();
    assert!(matches!(
        reassembler.push(&frame),
        Err(ChannelError::Format(FormatError::TooLong { .. }))
    ));
    let largest = u32::try_from(MAX_MESSAGE_LEN).unwrap().to_be_bytes();
    let frame = [&[START][..], &largest, &[0]].concat();
    assert!(reassembler.push(&frame).unwrap().is_none());
    // Naming the largest total ties up only what came.
    let partial = reassembler.partial.as_ref().unwrap();
    assert!(
        partial.capacity() <= FIRST_RESERVE,
        "{}",
        partial.capacity()
    );
}

#[test]
fn a_lower_limit_holds_from_the_next_message() {
    let mut reassembler = Reassembler::new(1000);
    let start = |total: u32| [&[START][..], &total.to_be_bytes(), &[1; 10]].concat();
    assert!(matches!(
        reassembler.push(&start(1001)),
        Err(ChannelError::Format(FormatError::TooLong {
            limit: 1000,
            actual: 1001,
            ..
        }))
    ));
    assert!(reassembler.push(&start(1000)).unwrap().is_none());
    reassembler.set_limit(20);
    let rest = [&[CONTINUE][..], &[2; 990]].concat();
    assert_eq!(reassembler.push(&rest).unwrap().unwrap().len(), 1000);
    assert!(reassembler.push(&start(21)).is_err());
    reassembler.set_limit(usize::MAX);
    assert_eq!(reassembler.limit, MAX_MESSAGE_LEN);
}

#[test]
fn a_growing_message_moves_to_a_larger_buffer_and_never_past_its_total() {
    let total = 3 * FIRST_RESERVE + 7;
    let mut reassembler = Reassembler::default();
    let start = [
        &[START][..],
        &u32::try_from(total).unwrap().to_be_bytes(),
        &[9; 100],
    ]
    .concat();
    assert!(reassembler.push(&start).unwrap().is_none());
    let mut sent = 100;
    let mut joined = None;
    while joined.is_none() {
        let len = 4000.min(total - sent);
        let chunk: Vec<u8> = (sent..sent + len).map(|index| index as u8).collect();
        joined = reassembler
            .push(&[&[CONTINUE][..], &chunk].concat())
            .unwrap();
        sent += len;
        if let Some(partial) = &reassembler.partial {
            assert!(partial.capacity() <= total);
        }
    }
    let joined = joined.unwrap();
    assert_eq!(joined.len(), total);
    assert!(joined.capacity() <= total);
    assert_eq!(&joined[..100], &[9; 100]);
    assert_eq!(joined[total - 1], (total - 1) as u8);
}

#[test]
fn the_reassembler_refuses_empty_and_unknown_frames() {
    let mut reassembler = Reassembler::default();
    assert!(matches!(
        reassembler.push(&[]),
        Err(ChannelError::Format(FormatError::Truncated { .. }))
    ));
    assert!(matches!(
        reassembler.push(&[0x03, 1]),
        Err(ChannelError::Format(FormatError::UnknownTag(3)))
    ));
}

proptest! {
    #[test]
    fn messages_survive_arbitrary_frame_sizes(
        lens in proptest::collection::vec(0usize..3000, 1..6),
        limits in proptest::collection::vec(MIN_FRAME_LEN..200, 1..20),
    ) {
        let mut outbox = Outbox::default();
        let sent: Vec<Vec<u8>> = lens.iter().map(|len| message(*len).to_vec()).collect();
        for message in &sent {
            outbox.push(Zeroizing::new(message.clone()));
        }
        prop_assert_eq!(transfer(&mut outbox, &limits), sent);
    }

    #[test]
    fn a_message_split_at_arbitrary_points_is_joined(
        len in 2usize..4000,
        cuts in proptest::collection::btree_set(1usize..4000, 1..30),
    ) {
        let whole = message(len);
        let mut points: Vec<usize> = cuts.into_iter().filter(|cut| *cut < len).collect();
        prop_assume!(!points.is_empty());
        points.push(len);
        let mut reassembler = Reassembler::default();
        let total = u32::try_from(len).unwrap().to_be_bytes();
        let first = [&[START][..], &total, &whole[..points[0]]].concat();
        prop_assert!(reassembler.push(&first).unwrap().is_none());
        let mut joined = None;
        for pair in points.windows(2) {
            let frame = [&[CONTINUE][..], &whole[pair[0]..pair[1]]].concat();
            joined = reassembler.push(&frame).unwrap();
        }
        prop_assert_eq!(joined.map(|message| message.to_vec()), Some(whole.to_vec()));
    }

    #[test]
    fn arbitrary_frames_never_panic(frames in proptest::collection::vec(proptest::collection::vec(any::<u8>(), 0..64), 0..16)) {
        let mut reassembler = Reassembler::default();
        for frame in frames {
            if reassembler.push(&frame).is_err() {
                break;
            }
        }
    }
}
