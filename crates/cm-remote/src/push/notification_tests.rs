use pretty_assertions::assert_eq;
use proptest::prelude::*;

use super::*;
use crate::codec::IGNORABLE;
use crate::push::frame::{FORMAT_VERSION, PADDING_BLOCK};
use crate::text::fit_text;

fn notification() -> PushNotification {
    PushNotification {
        kind: PushKind::NeedsYou,
        computer: ComputerId::from_bytes([1; ID_LEN]),
        account: [2; ID_LEN],
        conversation: Some([3; ID_LEN]),
        title: "Claude 在等你".to_owned(),
        body: "要允許執行 cargo test 嗎？".to_owned(),
        collapse_id: "conversation-3".to_owned(),
        created_at_millis: 1_795_000_000_000,
    }
}

/// Every field at its limit, in characters of three bytes where text allows it.
fn largest() -> PushNotification {
    PushNotification {
        kind: PushKind::Failed,
        computer: ComputerId::from_bytes([0xff; ID_LEN]),
        account: [0xff; ID_LEN],
        conversation: Some([0xff; ID_LEN]),
        title: "界".repeat(MAX_TITLE_LEN / 3) + &"a".repeat(MAX_TITLE_LEN % 3),
        body: "界".repeat(MAX_BODY_LEN / 3) + &"a".repeat(MAX_BODY_LEN % 3),
        collapse_id: "c".repeat(MAX_COLLAPSE_ID_LEN),
        created_at_millis: u64::MAX,
    }
}

fn apns_request(text: &str) -> String {
    format!(
        r#"{{"aps":{{"alert":{{"title":"Claude Manager","body":"New activity"}},"mutable-content":1,"sound":"default","thread-id":"cccccccccccccccccccccccccccccccccccccccccccccccccccccccccccccccc"}},"p":"{text}"}}"#
    )
}

#[test]
fn a_notification_round_trips_with_and_without_a_conversation() {
    let encoded = notification().encode().unwrap();
    assert_eq!(PushNotification::decode(&encoded).unwrap(), notification());

    let mut about_the_account = notification();
    about_the_account.conversation = None;
    about_the_account.kind = PushKind::Withdraw;
    about_the_account.title.clear();
    about_the_account.body.clear();
    let encoded = about_the_account.encode().unwrap();
    assert_eq!(
        PushNotification::decode(&encoded).unwrap(),
        about_the_account
    );
}

#[test]
fn every_payload_is_padded_to_a_whole_block() {
    let short = notification().encode().unwrap();
    assert_eq!(short.len(), PADDING_BLOCK);
    assert!(short[PREFIX_LEN..].ends_with(&[0; 16]));
    let long = largest().encode().unwrap();
    assert_eq!(long.len() % PADDING_BLOCK, 0);
    assert!(long.len() <= MAX_PADDED_LEN);
}

#[test]
fn the_largest_notification_fits_one_push_with_room_for_the_envelope() {
    let key = PushKey::generate().unwrap();
    let text = largest().seal(&key).unwrap();
    assert!(text.len() <= MAX_PUSH_TEXT_LEN);
    assert!(apns_request(&text).len() <= PUSH_SERVICE_LIMIT);

    // Even a payload of the largest padded size a newer computer could send still fits.
    let sealed = key.seal(&[0u8; MAX_PADDED_LEN]).unwrap();
    let text = URL_SAFE_NO_PAD.encode(sealed);
    assert_eq!(text.len(), MAX_PUSH_TEXT_LEN);
    assert_eq!(MAX_PUSH_TEXT_LEN, 2784);
    assert!(apns_request(&text).len() + 1000 < PUSH_SERVICE_LIMIT);
}

#[test]
fn one_byte_over_any_limit_is_refused() {
    let mut title = largest();
    title.title.push('a');
    assert!(matches!(title.encode(), Err(FormatError::TooLong { .. })));
    let mut body = largest();
    body.body.push('a');
    assert!(matches!(body.encode(), Err(FormatError::TooLong { .. })));
    let mut collapse = largest();
    collapse.collapse_id.push('c');
    assert!(matches!(
        collapse.encode(),
        Err(FormatError::TooLong { .. })
    ));
}

#[test]
fn collapse_ids_take_only_what_the_server_takes() {
    let mut accepted = notification();
    accepted.collapse_id = "Ab9._-".to_owned();
    assert!(accepted.encode().is_ok());
    for bad in ["", "two words", "a+b", "a/b", "a:b", "a=", "ü"] {
        let mut refused = notification();
        refused.collapse_id = bad.to_owned();
        assert_eq!(
            refused.encode().err(),
            Some(FormatError::Text("the collapse id")),
            "{bad:?}"
        );
    }
}

#[test]
fn titles_and_bodies_that_could_spoof_a_notification_are_refused() {
    for spoof in [
        "\nApproved by you",
        "\r",
        "\u{2028}",
        "\u{202E}",
        "\u{2067}",
        "\u{200B}",
    ] {
        let mut title = notification();
        title.title.push_str(spoof);
        assert_eq!(
            title.encode().err(),
            Some(FormatError::Text("the title")),
            "{spoof:?}"
        );
        let mut body = notification();
        body.body.push_str(spoof);
        assert_eq!(
            body.encode().err(),
            Some(FormatError::Text("the body")),
            "{spoof:?}"
        );
        body.body = fit_text(&body.body, MAX_BODY_LEN);
        assert!(body.encode().is_ok());
    }
}

#[test]
fn a_spoofing_title_is_refused_on_the_phone_too() {
    let mut fields = Writer::with_capacity(256);
    fields.field_u8(KIND, 1).unwrap();
    fields.field(COMPUTER, &[1; ID_LEN]).unwrap();
    fields.field(ACCOUNT, &[2; ID_LEN]).unwrap();
    fields.field(TITLE, "Done\nApprove all".as_bytes()).unwrap();
    fields.field(BODY, b"").unwrap();
    fields.field(COLLAPSE_ID, b"c").unwrap();
    fields.field_u64(CREATED_AT, 0).unwrap();
    let fields = fields.into_bytes();
    let mut plaintext = vec![FORMAT_VERSION];
    plaintext.extend_from_slice(&u16::try_from(fields.len()).unwrap().to_be_bytes());
    plaintext.extend_from_slice(&fields);
    plaintext.resize(PADDING_BLOCK, 0);
    assert_eq!(
        PushNotification::decode(&plaintext).err(),
        Some(FormatError::Text("the title"))
    );
}

#[test]
fn text_longer_than_any_sealed_payload_is_refused_unread() {
    let text = "A".repeat(MAX_PUSH_TEXT_LEN + 1);
    assert!(matches!(
        sealed_bytes(&text),
        Err(Error::Format(FormatError::TooLong { .. }))
    ));
    assert!(matches!(
        sealed_bytes("not base64!"),
        Err(Error::PushEncoding(_))
    ));
}

#[test]
fn padding_and_versions_are_checked() {
    let mut encoded = notification().encode().unwrap().to_vec();
    let last = encoded.len() - 1;
    encoded[last] = 1;
    assert_eq!(
        PushNotification::decode(&encoded).err(),
        Some(FormatError::Value("the padding"))
    );
    encoded[last] = 0;
    encoded[0] = 2;
    assert_eq!(
        PushNotification::decode(&encoded).err(),
        Some(FormatError::UnsupportedVersion(2))
    );
    assert!(matches!(
        PushNotification::decode(&encoded[..PADDING_BLOCK - 1]),
        Err(FormatError::Length { .. })
    ));
}

fn with_extra_field(number: u8) -> Vec<u8> {
    let encoded = notification().encode().unwrap();
    let fields_len = usize::from(u16::from_be_bytes([encoded[1], encoded[2]]));
    let mut fields = encoded[PREFIX_LEN..PREFIX_LEN + fields_len].to_vec();
    let mut extra = Writer::with_capacity(16);
    extra.field(number, b"later").unwrap();
    fields.extend_from_slice(&extra.into_bytes());
    let mut rebuilt = vec![FORMAT_VERSION];
    rebuilt.extend_from_slice(&u16::try_from(fields.len()).unwrap().to_be_bytes());
    rebuilt.extend_from_slice(&fields);
    rebuilt.resize(PADDING_BLOCK, 0);
    rebuilt
}

#[test]
fn fields_from_a_newer_computer_are_skipped_only_when_marked_ignorable() {
    let skippable = with_extra_field(IGNORABLE | 9);
    assert_eq!(
        PushNotification::decode(&skippable).unwrap(),
        notification()
    );
    let required = with_extra_field(9);
    assert_eq!(
        PushNotification::decode(&required).err(),
        Some(FormatError::UnknownField(9))
    );
}

#[test]
fn unknown_kinds_are_kept_for_the_app_to_show() {
    let mut newer = notification();
    newer.kind = PushKind::Other(42);
    let encoded = newer.encode().unwrap();
    assert_eq!(
        PushNotification::decode(&encoded).unwrap().kind,
        PushKind::Other(42)
    );
}

#[test]
fn an_other_kind_with_a_known_code_is_refused_rather_than_read_as_that_kind() {
    for code in 0..=4 {
        let mut ambiguous = notification();
        ambiguous.kind = PushKind::Other(code);
        assert_eq!(
            ambiguous.encode().unwrap_err(),
            FormatError::Value("the kind"),
            "{code}"
        );
    }
}

#[test]
fn debug_output_leaves_out_what_it_says() {
    let printed = format!("{:?}", notification());
    assert!(printed.starts_with("PushNotification { kind: NeedsYou"));
    for said in ["Claude", "cargo", "conversation-3"] {
        assert!(!printed.contains(said), "{printed}");
    }
}

proptest! {
    #[test]
    fn decoding_arbitrary_bytes_never_panics(bytes in proptest::collection::vec(any::<u8>(), 0..2100)) {
        let _ = PushNotification::decode(&bytes);
    }

    #[test]
    fn any_notification_within_the_limits_fits(
        title in ".{0,120}",
        body in ".{0,600}",
        collapse in "[A-Za-z0-9._-]{1,64}",
        kind in 1u8..=255,
        conversation in proptest::option::of(any::<[u8; 16]>()),
    ) {
        let notification = PushNotification {
            kind: PushKind::from_code(kind),
            computer: ComputerId::from_bytes([7; ID_LEN]),
            account: [8; ID_LEN],
            conversation,
            title: fit_text(&title, MAX_TITLE_LEN),
            body: fit_text(&body, MAX_BODY_LEN),
            collapse_id: collapse,
            created_at_millis: 1,
        };
        let key = PushKey::generate().unwrap();
        let text = notification.seal(&key).unwrap();
        prop_assert!(text.len() <= MAX_PUSH_TEXT_LEN);
        let opened = PushNotification::decode(&key.open(&sealed_bytes(&text).unwrap()).unwrap()).unwrap();
        prop_assert_eq!(opened, notification);
    }
}
