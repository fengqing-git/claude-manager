use pretty_assertions::assert_eq;

use super::*;

const PHONE_ID: DeviceId =
    DeviceId::from_bytes(0x0011_2233_4455_6677_8899_aabb_ccdd_eeff_u128.to_be_bytes());
const COMPUTER_ID: DeviceId =
    DeviceId::from_bytes(0xffee_ddcc_bbaa_9988_7766_5544_3322_1100_u128.to_be_bytes());

#[test]
fn a_data_frame_has_the_servers_layout() {
    let frame = data(COMPUTER_ID, 0x0102_0304, b"sealed");
    assert_eq!(frame.len(), DATA_HEADER + 6);
    assert_eq!(frame[0], DATA);
    assert_eq!(&frame[1..17], COMPUTER_ID.as_bytes());
    assert_eq!(&frame[17..21], &[1, 2, 3, 4]);
    let readdressed = server::readdress(&frame, PHONE_ID);
    assert_eq!(
        parse(&readdressed),
        Ok(ServerFrame::Data {
            from: PHONE_ID,
            sequence: 0x0102_0304,
            payload: b"sealed",
        })
    );
}

#[test]
fn reads_the_servers_hello_presence_and_undeliverable() {
    let frame = server::hello(PHONE_ID, 65536, 60);
    assert_eq!(frame.len(), 24);
    assert_eq!(
        parse(&frame),
        Ok(ServerFrame::Hello {
            version: 1,
            device: PHONE_ID,
            max_payload: 65536,
            idle_seconds: 60,
        })
    );
    let mut presence = vec![PRESENCE];
    presence.extend_from_slice(PHONE_ID.as_bytes());
    presence.extend_from_slice(&[1, 2]);
    presence.extend_from_slice(COMPUTER_ID.as_bytes());
    presence.extend_from_slice(&[0, 1]);
    assert_eq!(presence.len(), 1 + 2 * 18);
    assert_eq!(
        parse(&presence),
        Ok(ServerFrame::Presence(vec![
            PresenceEntry {
                device: PHONE_ID,
                is_online: true,
                kind: DeviceKind::Phone,
            },
            PresenceEntry {
                device: COMPUTER_ID,
                is_online: false,
                kind: DeviceKind::Computer,
            },
        ]))
    );
    assert_eq!(parse(&[PRESENCE]), Ok(ServerFrame::Presence(vec![])));
    assert_eq!(parse(&[PRESENCE, 0, 0, 0, 0, 0]), Err(FrameError::Trailing));
    for (code, reason) in [
        (1, Undeliverable::Offline),
        (2, Undeliverable::Busy),
        (3, Undeliverable::RateLimited),
    ] {
        let frame = server::undeliverable(COMPUTER_ID, u32::MAX, code);
        assert_eq!(frame.len(), 22);
        assert_eq!(
            parse(&frame),
            Ok(ServerFrame::Undeliverable {
                to: COMPUTER_ID,
                sequence: u32::MAX,
                reason,
            })
        );
    }
}

#[test]
fn reads_a_new_device_and_writes_the_computers_status() {
    let frame = server::new_device(PHONE_ID, 2, "Zoe 的 iPhone".as_bytes());
    assert_eq!(
        parse(&frame),
        Ok(ServerFrame::NewDevice {
            device: PHONE_ID,
            kind: Some(DeviceKind::Phone),
            name: "Zoe 的 iPhone",
        })
    );
    let odd = server::new_device(PHONE_ID, 9, b"x");
    assert!(matches!(
        parse(&odd),
        Ok(ServerFrame::NewDevice { kind: None, .. })
    ));
    assert_eq!(
        parse(&server::new_device(PHONE_ID, 2, b"")),
        Err(FrameError::Short)
    );
    assert_eq!(
        parse(&server::new_device(PHONE_ID, 2, &[0xff, 0xfe])),
        Err(FrameError::Value)
    );
    assert_eq!(
        parse(&server::new_device(PHONE_ID, 2, &[b'a'; 513])),
        Err(FrameError::TooLong)
    );
    assert_eq!(status(ComputerStatus::Asleep), [0x05, 0x01]);
    assert_eq!(status(ComputerStatus::RemoteOff), [0x05, 0x02]);
}

#[test]
fn refuses_what_it_cannot_read_and_names_unknown_types() {
    assert_eq!(parse(&[]), Err(FrameError::Empty));
    assert_eq!(parse(&[0x09]), Err(FrameError::Type(0x09)));
    assert_eq!(parse(&[0x05, 1, 2]), Err(FrameError::Type(0x05)));
    assert_eq!(parse(&[0x80]), Err(FrameError::Type(0x80)));
    assert_eq!(
        parse(&server::hello(PHONE_ID, 1, 1)[..23]),
        Err(FrameError::Short)
    );
    assert_eq!(parse(&data(PHONE_ID, 1, b"")), Err(FrameError::Short));
    assert_eq!(
        parse(&server::undeliverable(PHONE_ID, 1, 4)),
        Err(FrameError::Value)
    );
    let mut presence = server::presence(&[(PHONE_ID, true)]);
    presence[17] = 2;
    assert_eq!(parse(&presence), Err(FrameError::Value));
    let largest = data(PHONE_ID, 1, &vec![7u8; MAX_PAYLOAD]);
    assert!(parse(&largest).is_ok());
    let larger = data(PHONE_ID, 1, &vec![7u8; MAX_PAYLOAD + 1]);
    assert_eq!(parse(&larger), Err(FrameError::TooLong));
}
