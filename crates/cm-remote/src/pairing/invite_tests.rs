use pretty_assertions::assert_eq;
use proptest::prelude::*;

use super::*;

const SERVER: &str = "https://relay.example";
const ALLOWED: &[&str] = &["https://relay.example", "http://127.0.0.1:8787"];
// Throwaway values: the code is 32 bytes of 0x11, the secret 32 of 0x22.
const CODE: &str = "cmp_ERERERERERERERERERERERERERERERERERERERERERE";
const DEVICE: DeviceId = DeviceId::from_bytes([
    0x0f, 0x1e, 0x2d, 0x3c, 0x4b, 0x5a, 0x69, 0x78, 0x87, 0x96, 0xa5, 0xb4, 0xc3, 0xd2, 0xe1, 0xf0,
]);
const QR_ALPHANUMERIC: &str = "0123456789ABCDEFGHIJKLMNOPQRSTUVWXYZ $%*+-./:";

fn offer(secret: u8) -> PairingOffer {
    PairingOffer::from_parts(
        PublicKey::from_array([7; KEY_LEN]),
        Zeroizing::new([secret; SECRET_LEN]),
    )
}

fn invite() -> PairingInvite {
    PairingInvite::new(SERVER, CODE, DEVICE, offer(0x22)).unwrap()
}

fn decode(text: &str) -> Result<PairingInvite, InviteError> {
    PairingInvite::decode(text, ALLOWED)
}

fn assert_same(decoded: &PairingInvite, expected: &PairingInvite) {
    assert_eq!(decoded.server(), expected.server());
    assert_eq!(*decoded.sign_in_code(), *expected.sign_in_code());
    assert_eq!(decoded.computer_device(), expected.computer_device());
    assert_eq!(
        decoded.offer().computer_key(),
        expected.offer().computer_key()
    );
    assert_eq!(decoded.offer().secret(), expected.offer().secret());
}

#[test]
fn an_invite_round_trips_through_its_text() {
    let text = invite().encode();
    let decoded = decode(&text).unwrap();
    assert_same(&decoded, &invite());
    assert_eq!(*decoded.sign_in_code(), CODE);
    assert_eq!(decoded.encode(), text);
}

/// The phone core and the daemon may be built from different versions of this crate.
#[test]
fn the_layout_does_not_change() {
    assert_eq!(
        invite().encode().as_str(),
        "CMI2:B4PC2PCLLJUXRB4WUW2MHUXB6ADQOBYHA4DQOBYHA4DQOBYHA4DQOBYHA4DQOBYHA4DQOBYHA4DQOIRCEIRCEIRCEIRCEIRCEIRCEIRCEIRCEIRCEIRCEIRCEIRCEIRCCEIRCEIRCEIRCEIRCEIRCEIRCEIRCEIRCEIRCEIRCEIRCEIRCEIWQ5DUOBZTULZPOJSWYYLZFZSXQYLNOBWGK"
    );
    assert_eq!(PREFIX, format!("{FAMILY}{VERSION}{SEPARATOR}"));
}

#[test]
fn the_text_uses_only_what_a_qr_codes_alphanumeric_mode_holds() {
    let longest = PairingInvite::new(
        &format!("https://{}", "a".repeat(MAX_SERVER_LEN - 8)),
        CODE,
        DEVICE,
        offer(0xff),
    )
    .unwrap();
    for text in [invite().encode(), longest.encode()] {
        assert!(
            text.chars()
                .all(|character| QR_ALPHANUMERIC.contains(character))
        );
    }
    assert_eq!(longest.encode().len(), MAX_INVITE_LEN);
}

#[test]
fn a_scanner_that_changes_case_or_adds_a_line_break_does_no_harm() {
    let text = invite().encode();
    for scanned in [text.to_lowercase(), format!(" {}\r\n", text.as_str())] {
        assert_same(&decode(&scanned).unwrap(), &invite());
    }
}

#[test]
fn only_servers_the_phone_allows_are_accepted() {
    let elsewhere =
        PairingInvite::new("https://relay.example.net", CODE, DEVICE, offer(1)).unwrap();
    assert_eq!(
        decode(&elsewhere.encode()).err(),
        Some(InviteError::ServerNotAllowed)
    );
    assert_eq!(
        PairingInvite::decode(&invite().encode(), &[]).err(),
        Some(InviteError::ServerNotAllowed)
    );
    let local = PairingInvite::new("http://127.0.0.1:8787", CODE, DEVICE, offer(1)).unwrap();
    assert_eq!(
        decode(&local.encode()).unwrap().server(),
        "http://127.0.0.1:8787"
    );
}

#[test]
fn servers_must_be_plain_base_urls() {
    for good in [
        "https://a",
        "http://[::1]:8080",
        "https://relay.example/base",
    ] {
        assert!(
            PairingInvite::new(good, CODE, DEVICE, offer(1)).is_ok(),
            "{good}"
        );
    }
    let too_long = format!("https://{}", "a".repeat(MAX_SERVER_LEN - 7));
    for bad in [
        "",
        "relay.example",
        "ftp://relay.example",
        "https://",
        "https://relay.example/",
        "https:///relay",
        "https://user@relay.example",
        "https://relay.example?x=1",
        "https://relay.example#x",
        "https://relay example",
        "https://relay.example\n",
        "https://ŕelay.example",
        "HTTPS://relay.example",
        too_long.as_str(),
    ] {
        assert_eq!(
            PairingInvite::new(bad, CODE, DEVICE, offer(1)).err(),
            Some(InviteError::Field("the server")),
            "{bad:?}"
        );
    }
}

#[test]
fn sign_in_codes_must_have_the_servers_format() {
    for bad in [
        "",
        "ERERERERERERERERERERERERERERERERERERERERERE",
        "CMP_ERERERERERERERERERERERERERERERERERERERERERE",
        "cmp_ERERERERERERERERERERERERERERERERERERERERER",
        "cmp_ERERERERERERERERERERERERERERERERERERERERERER",
        "cmp_ERERERERERERERERERERERERERERERERERERERERER+",
        "cmp_ERERERERERERERERERERERERERERERERERERERERER=",
        // The last character carries two bits beyond the 32 bytes; they must be zero.
        "cmp_ERERERERERERERERERERERERERERERERERERERERERF",
    ] {
        assert_eq!(
            PairingInvite::new(SERVER, bad, DEVICE, offer(1)).err(),
            Some(InviteError::Field("the sign-in code")),
            "{bad:?}"
        );
    }
    let underscores = "cmp_-_-_-_-_-_-_-_-_-_-_-_-_-_-_-_-_-_-_-_-_-_w";
    let invite = PairingInvite::new(SERVER, underscores, DEVICE, offer(1)).unwrap();
    assert_eq!(*invite.sign_in_code(), underscores);
}

#[test]
fn text_that_is_not_an_invite_or_is_newer_is_told_apart() {
    for other in [
        "",
        "https://relay.example",
        "cmpair1.AAAA",
        "CMI",
        "CMI2",
        "CMX2:AAAA",
        "CMI:AA",
        "CMI01:AA",
        "CMI+1:AA",
        "CMI999:AA",
        "界界界界",
    ] {
        assert_eq!(
            decode(other).err(),
            Some(InviteError::NotAnInvite),
            "{other:?}"
        );
    }
    let newer = invite().encode().replacen("CMI2:", "CMI3:", 1);
    assert_eq!(
        decode(&newer).err(),
        Some(InviteError::UnsupportedVersion(3))
    );
    // The first pairing handshake's invites have the same layout, but nothing reads them now.
    let first = invite().encode().replacen("CMI2:", "CMI1:", 1);
    assert_eq!(
        decode(&first).err(),
        Some(InviteError::UnsupportedVersion(1))
    );
}

#[test]
fn damaged_or_oversized_text_is_refused() {
    let text = invite().encode();
    let cut = &text[..text.len() - 1];
    let short = &text[..PREFIX.len() + base32::encoded_len(FIXED_LEN)];
    let spaced = text.replacen('B', " B", 1);
    let padded = format!("{}=", text.as_str());
    for damaged in [cut, short, spaced.as_str(), padded.as_str(), "CMI2:"] {
        assert!(decode(damaged).is_err(), "{damaged:?}");
    }
    assert_eq!(decode(&spaced).err(), Some(InviteError::Damaged));
    let oversized = format!("{}{}", text.as_str(), "A".repeat(MAX_INVITE_LEN));
    assert!(matches!(
        decode(&oversized),
        Err(InviteError::TooLong { .. })
    ));
}

#[test]
fn nothing_secret_is_printed_or_echoed() {
    let invite = invite();
    let secret_texts = [
        CODE.to_owned(),
        "ERERERERERER".to_owned(),
        "IiIiIiIi".to_owned(),
        "EIRCEIRC".to_owned(),
        "CEIRCEIR".to_owned(),
        "34, 34".to_owned(),
        "17, 17".to_owned(),
    ];
    let printed = format!("{invite:?}");
    assert!(printed.contains(SERVER) && printed.contains("0f1e2d3c-4b5a"));
    let mut tampered = invite.encode().replacen("CMI2:", "CMI2:A", 1);
    tampered.push('A');
    let errors = [
        decode(&tampered).unwrap_err(),
        PairingInvite::new(SERVER, &format!("{CODE}x"), DEVICE, offer(0x22)).unwrap_err(),
        PairingInvite::new(
            SERVER,
            "cmp_ERERERERERERERERERERERERERERERERERERERERER!",
            DEVICE,
            offer(0x22),
        )
        .unwrap_err(),
    ];
    for shown in std::iter::once(printed).chain(
        errors
            .iter()
            .flat_map(|error| [error.to_string(), format!("{error:?}")]),
    ) {
        for secret in &secret_texts {
            assert!(!shown.contains(secret.as_str()), "{shown} shows {secret}");
        }
    }
}

proptest! {
    #[test]
    fn decoding_arbitrary_text_never_panics(text in ".{0,400}") {
        let _ = decode(&text);
    }

    #[test]
    fn decoding_arbitrary_bytes_after_the_prefix_never_panics(bytes in proptest::collection::vec(any::<u8>(), 0..300)) {
        let mut text = String::from(PREFIX);
        base32::encode_into(&bytes, &mut text);
        if let Ok(invite) = PairingInvite::decode(&text, &[]) {
            prop_assert!(false, "an invite naming no allowed server was accepted: {invite:?}");
        }
        let _ = PairingInvite::parse(&text);
    }

    #[test]
    fn encoding_then_decoding_is_the_identity(
        host in "[a-z0-9]([a-z0-9-]{0,40}[a-z0-9])?(\\.[a-z]{2,10}){0,3}",
        port in proptest::option::of(1u16..),
        is_https in any::<bool>(),
        code in any::<[u8; CODE_LEN]>(),
        device in any::<[u8; 16]>(),
        key in any::<[u8; KEY_LEN]>(),
        secret in any::<[u8; SECRET_LEN]>(),
    ) {
        let scheme = if is_https { "https" } else { "http" };
        let server = match port {
            Some(port) => format!("{scheme}://{host}:{port}"),
            None => format!("{scheme}://{host}"),
        };
        let mut code_text = String::from(CODE_PREFIX);
        URL_SAFE_NO_PAD.encode_string(code, &mut code_text);
        let offer = PairingOffer::from_parts(PublicKey::from_array(key), Zeroizing::new(secret));
        let made = PairingInvite::new(&server, &code_text, DeviceId::from_bytes(device), offer).unwrap();
        let text = made.encode();
        prop_assert!(text.len() <= MAX_INVITE_LEN);
        let read = PairingInvite::decode(&text, &[server.as_str()]).unwrap();
        prop_assert_eq!(read.server(), server.as_str());
        let sign_in_code = read.sign_in_code();
        prop_assert_eq!(sign_in_code.as_str(), code_text.as_str());
        prop_assert_eq!(read.computer_device(), DeviceId::from_bytes(device));
        prop_assert_eq!(read.offer().computer_key(), PublicKey::from_array(key));
        prop_assert_eq!(read.offer().secret(), &secret);
        prop_assert_eq!(read.encode(), text);
    }
}
