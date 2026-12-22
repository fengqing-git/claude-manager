use serde_json::json;

use crate::{
    Decoder, MAX_SOUND_BYTES, MAX_SOUND_DELAY_MS, SOUND_FRAME_BYTES, ToGuest, ToHost, VERSION,
    encode,
};

#[test]
fn sound_travels_with_its_samples() {
    let sound = ToHost::Sound { position: 72_000 };
    let samples: Vec<u8> = (0..3840).map(|byte| (byte % 251) as u8).collect();
    let bytes = encode(&sound, &samples).unwrap();
    let mut decoder = Decoder::new();
    let mut received = Vec::new();
    for piece in bytes.chunks(1000) {
        decoder.push(piece);
        received.extend(decoder.next::<ToHost>().unwrap());
    }
    assert_eq!(received, [(sound, samples)]);
    assert_eq!(
        serde_json::to_value(ToHost::Sound { position: 5 }).unwrap(),
        json!({"type": "sound", "position": 5})
    );
}

#[test]
fn sound_is_bounded() {
    let sound = ToHost::Sound { position: 0 };
    assert!(sound.validate(SOUND_FRAME_BYTES).is_ok());
    assert!(sound.validate(MAX_SOUND_BYTES).is_ok());
    for length in [0, 3, 3842, MAX_SOUND_BYTES + SOUND_FRAME_BYTES] {
        assert!(sound.validate(length).is_err(), "{length}");
    }
    let endless = ToHost::Sound { position: u64::MAX };
    assert!(endless.validate(3840).is_err());

    let wish = |delay_ms| ToGuest::Sound {
        wanted: true,
        delay_ms,
    };
    assert!(wish(0).validate().is_ok());
    assert!(wish(MAX_SOUND_DELAY_MS).validate().is_ok());
    assert!(wish(MAX_SOUND_DELAY_MS + 1).validate().is_err());
    assert!(wish(60).validate_payload(4).is_err());
    assert_eq!(
        serde_json::to_value(wish(60)).unwrap(),
        json!({"type": "sound", "wanted": true, "delay_ms": 60})
    );
}

#[test]
fn hellos_from_before_have_no_sound_and_those_without_it_are_as_before() {
    let from_linux = json!({"type": "hello", "version": VERSION, "app_version": "1.2.3"});
    let from_here = json!({
        "type": "hello", "version": VERSION, "scale": 2, "output_width": 1440,
        "output_height": 900, "dark": false, "frames_in_flight": 2
    });
    let linux: ToHost = serde_json::from_value(from_linux.clone()).unwrap();
    let here: ToGuest = serde_json::from_value(from_here.clone()).unwrap();
    assert!(matches!(linux, ToHost::Hello { sound: false, .. }));
    assert!(matches!(here, ToGuest::Hello { sound: false, .. }));
    assert_eq!(serde_json::to_value(&linux).unwrap(), from_linux);
    assert_eq!(serde_json::to_value(&here).unwrap(), from_here);
}

/// The hello as programs from before know it: what they do not know, they do not mind.
#[derive(Debug, PartialEq, serde::Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
enum Before {
    Hello { version: u32 },
}

#[test]
fn programs_from_before_understand_a_hello_with_sound() {
    let hello = ToHost::Hello {
        version: VERSION,
        app_version: None,
        sound: true,
    };
    let value = serde_json::to_value(&hello).unwrap();
    assert_eq!(value["sound"], json!(true));
    assert_eq!(
        serde_json::from_value::<ToHost>(value.clone()).unwrap(),
        hello
    );
    assert_eq!(
        serde_json::from_value::<Before>(value).unwrap(),
        Before::Hello { version: VERSION }
    );
}
