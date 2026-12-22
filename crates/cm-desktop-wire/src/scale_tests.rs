use serde::Deserialize;
use serde_json::json;

use super::*;
use crate::{Decoder, FrameRect, ToGuest, ToHost, VERSION, encode};

/// `hello`, `output` and `frame` as apps and display programs from before fractional scales
/// read them.
#[derive(Debug, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
enum Before {
    Hello {
        scale: u32,
        output_width: u32,
        output_height: u32,
    },
    Output {
        scale: u32,
        width: u32,
        height: u32,
    },
    Frame {
        scale: u32,
        width: u32,
        height: u32,
        rects: Vec<FrameRect>,
    },
}

fn hello(scale: u32, scale_120: Option<u32>) -> ToGuest {
    ToGuest::Hello {
        version: VERSION,
        scale,
        output_width: 1536,
        output_height: 824,
        dark: false,
        frames_in_flight: 2,
        scale_120,
        work_area: None,
        sound: false,
    }
}

fn output(scale: u32, scale_120: Option<u32>) -> ToGuest {
    ToGuest::Output {
        scale,
        width: 1536,
        height: 824,
        scale_120,
        work_area: None,
    }
}

fn frame(scale: u32, scale_120: Option<u32>) -> ToHost {
    ToHost::Frame {
        id: 1,
        serial: 7,
        scale,
        scale_120,
        width: 2560,
        height: 1550,
        rects: vec![FrameRect {
            x: 0,
            y: 0,
            width: 2560,
            height: 1550,
            len: 4,
        }],
    }
}

#[test]
fn whole_scale_is_the_next_one_up() {
    for (scale_120, whole) in [
        (120, 1),
        (121, 2),
        (150, 2),
        (180, 2),
        (210, 2),
        (240, 2),
        (300, 3),
        (480, 4),
    ] {
        assert_eq!(whole_scale(scale_120), whole, "{scale_120}");
    }
}

#[test]
fn takes_fractional_scales_from_one_to_the_highest_with_their_whole_scale() {
    for (scale, scale_120) in [(1, 120), (2, 150), (2, 180), (2, 240), (3, 270), (4, 480)] {
        assert!(
            hello(scale, Some(scale_120)).validate().is_ok(),
            "{scale_120}"
        );
        assert!(
            output(scale, Some(scale_120)).validate().is_ok(),
            "{scale_120}"
        );
        assert!(
            frame(scale, Some(scale_120)).validate(4).is_ok(),
            "{scale_120}"
        );
    }
}

#[test]
fn refuses_a_fractional_scale_out_of_range_or_apart_from_its_whole_scale() {
    for (scale, scale_120) in [
        (1, 0),
        (1, 119),
        (4, 481),
        (5, 600),
        (1, 150),
        (3, 150),
        (2, 120),
        (0, 0),
    ] {
        assert!(
            hello(scale, Some(scale_120)).validate().is_err(),
            "{scale}/{scale_120}"
        );
        assert!(
            output(scale, Some(scale_120)).validate().is_err(),
            "{scale}/{scale_120}"
        );
        assert!(
            frame(scale, Some(scale_120)).validate(4).is_err(),
            "{scale}/{scale_120}"
        );
    }
}

#[test]
fn without_a_fractional_scale_the_messages_are_what_they_were() {
    assert_eq!(
        serde_json::to_value(hello(2, None)).unwrap(),
        json!({"type": "hello", "version": VERSION, "scale": 2, "output_width": 1536,
               "output_height": 824, "dark": false, "frames_in_flight": 2})
    );
    assert_eq!(
        serde_json::to_value(output(2, None)).unwrap(),
        json!({"type": "output", "scale": 2, "width": 1536, "height": 824})
    );
    let value = serde_json::to_value(frame(2, None)).unwrap();
    assert!(value.get("scale_120").is_none(), "{value}");
}

#[test]
fn a_program_from_before_reads_the_whole_scale_of_new_messages() {
    let Before::Hello {
        scale,
        output_width,
        output_height,
    } = serde_json::from_value(serde_json::to_value(hello(2, Some(150))).unwrap()).unwrap()
    else {
        panic!("not a hello");
    };
    assert_eq!((scale, output_width, output_height), (2, 1536, 824));
    let Before::Output {
        scale,
        width,
        height,
    } = serde_json::from_value(serde_json::to_value(output(2, Some(180))).unwrap()).unwrap()
    else {
        panic!("not an output");
    };
    assert_eq!((scale, width, height), (2, 1536, 824));
    let Before::Frame {
        scale,
        width,
        height,
        rects,
    } = serde_json::from_value(serde_json::to_value(frame(2, Some(150))).unwrap()).unwrap()
    else {
        panic!("not a frame");
    };
    assert_eq!((scale, width, height, rects.len()), (2, 2560, 1550, 1));
}

#[test]
fn messages_from_a_program_from_before_have_no_fractional_scale() {
    let old_hello: ToGuest = serde_json::from_value(json!({
        "type": "hello", "version": VERSION, "scale": 2,
        "output_width": 1440, "output_height": 900, "dark": false, "frames_in_flight": 2
    }))
    .unwrap();
    assert!(matches!(
        old_hello,
        ToGuest::Hello {
            scale: 2,
            scale_120: None,
            ..
        }
    ));
    assert!(old_hello.validate().is_ok());
    let old_output: ToGuest =
        serde_json::from_value(json!({"type": "output", "scale": 1, "width": 1, "height": 1}))
            .unwrap();
    assert!(matches!(
        old_output,
        ToGuest::Output {
            scale_120: None,
            ..
        }
    ));
    let old_frame: ToHost = serde_json::from_value(json!({
        "type": "frame", "id": 1, "serial": 1, "scale": 2, "width": 4, "height": 4,
        "rects": [{"x": 0, "y": 0, "width": 4, "height": 4, "len": 4}]
    }))
    .unwrap();
    assert!(matches!(
        old_frame,
        ToHost::Frame {
            scale: 2,
            scale_120: None,
            ..
        }
    ));
    assert!(old_frame.validate(4).is_ok());
}

/// The decoder ignores fields it does not know, which is what lets either side add one; a
/// message type it does not know ends the session, so new information rides on old messages.
#[test]
fn the_decoder_skips_unknown_fields_but_not_unknown_messages() {
    let mut decoder = Decoder::new();
    let header = br#"{"type":"output","scale":2,"width":3,"height":4,"later":[1,2]}"#;
    let mut bytes = Vec::new();
    bytes.extend_from_slice(&(header.len() as u32).to_le_bytes());
    bytes.extend_from_slice(&0u32.to_le_bytes());
    bytes.extend_from_slice(header);
    decoder.push(&bytes);
    let (message, _) = decoder.next::<ToGuest>().unwrap().unwrap();
    assert_eq!(
        message,
        ToGuest::Output {
            scale: 2,
            width: 3,
            height: 4,
            scale_120: None,
            work_area: None,
        }
    );

    let mut decoder = Decoder::new();
    let header = br#"{"type":"scale","scale_120":150}"#;
    let mut bytes = Vec::new();
    bytes.extend_from_slice(&(header.len() as u32).to_le_bytes());
    bytes.extend_from_slice(&0u32.to_le_bytes());
    bytes.extend_from_slice(header);
    decoder.push(&bytes);
    assert!(decoder.next::<ToGuest>().is_err());
}

#[test]
fn a_fractional_scale_survives_the_wire() {
    let mut decoder = Decoder::new();
    decoder.push(&encode(&hello(2, Some(150)), b"").unwrap());
    decoder.push(&encode(&frame(2, Some(150)), &[0; 4]).unwrap());
    let (back, _) = decoder.next::<ToGuest>().unwrap().unwrap();
    assert_eq!(back, hello(2, Some(150)));
    let (back, payload) = decoder.next::<ToHost>().unwrap().unwrap();
    assert_eq!(back, frame(2, Some(150)));
    assert!(back.validate(payload.len()).is_ok());
}
