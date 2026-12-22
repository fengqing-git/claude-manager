//! Whatever is pasted, the parser answers without panicking, and anything it accepts is a
//! fragment it accepts again from storage.

mod samples;

use cm_proxy_link::{CoreSpec, LinkSecret, MAX_SPEC, parse};
use proptest::prelude::*;

const SCHEMES: &[&str] = &[
    "vless://",
    "vmess://",
    "trojan://",
    "ss://",
    "hysteria2://",
    "hy2://",
    "socks5://",
    "socks://",
    "http://",
    "https://",
    "wireguard://",
    "{",
    "[Interface]\n",
];

fn check_accepted(input: &str) -> Result<(), TestCaseError> {
    let Ok(parsed) = parse(input) else {
        return Ok(());
    };
    if let Some(name) = &parsed.name {
        prop_assert!(name.chars().count() <= 64 && !name.chars().any(char::is_control));
    }
    if let LinkSecret::Core(spec) = &parsed.secret {
        prop_assert!(spec.as_json().len() <= MAX_SPEC);
        let reread = CoreSpec::from_json(spec.as_json());
        prop_assert!(
            reread.as_ref() == Ok(spec),
            "stored spec refused: {reread:?}"
        );
        // The daemon tells a chained SOCKS5 server from a plain one by its description.
        let has_front = spec.value()["outbounds"].get(1).is_some();
        prop_assert!(!parsed.protocol.is_native() || (has_front && parsed.detail.is_some()));
    } else {
        prop_assert!(parsed.protocol.is_native() && parsed.detail.is_none());
    }
    Ok(())
}

/// A sample with one byte replaced, inserted or removed.
fn mutated() -> impl Strategy<Value = String> {
    let inputs: Vec<String> = samples::all()
        .into_iter()
        .map(|sample| sample.input)
        .collect();
    (
        prop::sample::select(inputs),
        any::<prop::sample::Index>(),
        any::<u8>(),
        0..3u8,
    )
        .prop_map(|(input, index, byte, operation)| {
            let mut bytes = input.into_bytes();
            let at = index.index(bytes.len().max(1)).min(bytes.len());
            match operation {
                0 if at < bytes.len() => bytes[at] = byte,
                1 => bytes.insert(at, byte),
                _ if at < bytes.len() => {
                    bytes.remove(at);
                }
                _ => {}
            }
            String::from_utf8_lossy(&bytes).into_owned()
        })
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(2048))]

    #[test]
    fn never_panics_on_arbitrary_text(input in any::<String>()) {
        check_accepted(&input)?;
    }

    #[test]
    fn never_panics_on_link_shaped_text(
        scheme in prop::sample::select(SCHEMES),
        rest in "[a-zA-Z0-9@:/?#&=%+\\-_.,\\[\\]{}\" \n]{0,200}",
    ) {
        check_accepted(&format!("{scheme}{rest}"))?;
    }

    #[test]
    fn never_panics_on_damaged_samples(input in mutated()) {
        check_accepted(&input)?;
    }
}
