use proptest::prelude::*;

use super::*;

const TOKEN: &str = "c2Vzc2lvbi10b2tlbi0x";

fn sequence(token: &str, url: &str, terminator: &str) -> Vec<u8> {
    format!(
        "\x1b]7701;open-url;t={token};u={}{terminator}",
        URL_SAFE_NO_PAD.encode(url)
    )
    .into_bytes()
}

fn run(chunks: &[&[u8]]) -> (Vec<u8>, Vec<Url>) {
    let mut interceptor = OscInterceptor::new(TOKEN.into());
    let mut out = Vec::new();
    for chunk in chunks {
        interceptor.feed(chunk, &mut out);
    }
    interceptor.finish(&mut out);
    let mut bytes = Vec::new();
    let mut urls = Vec::new();
    for item in out {
        match item {
            Filtered::Output(chunk) => bytes.extend_from_slice(&chunk),
            Filtered::OpenUrl(url) => urls.push(url),
            Filtered::Clipboard(write) => panic!("unexpected clipboard write: {write:?}"),
        }
    }
    (bytes, urls)
}

#[test]
fn strips_a_valid_sequence_and_reports_the_url() {
    for terminator in ["\x07", "\x1b\\"] {
        let mut input = b"before ".to_vec();
        input.extend(sequence(
            TOKEN,
            "https://claude.ai/oauth?code=x&state=y",
            terminator,
        ));
        input.extend_from_slice(b" after");
        let (bytes, urls) = run(&[&input]);
        assert_eq!(bytes, b"before  after");
        assert_eq!(urls.len(), 1);
        assert_eq!(urls[0].as_str(), "https://claude.ai/oauth?code=x&state=y");
    }
}

#[test]
fn reports_plain_http_pages_too() {
    let input = sequence(TOKEN, "http://localhost:5173/app?x=1", "\x07");
    let (bytes, urls) = run(&[&input]);
    assert!(bytes.is_empty());
    assert_eq!(urls.len(), 1);
    assert_eq!(urls[0].as_str(), "http://localhost:5173/app?x=1");
}

#[test]
fn strips_but_ignores_invalid_requests() {
    let too_long = format!("https://example.com/{}", "a".repeat(MAX_URL));
    for input in [
        sequence("wrong-token", "https://claude.ai/", "\x07"),
        sequence(TOKEN, "ftp://claude.ai/", "\x07"),
        sequence(TOKEN, "file:///etc/passwd", "\x07"),
        sequence(TOKEN, "claude://login", "\x07"),
        sequence(TOKEN, "javascript:alert(1)", "\x07"),
        sequence(TOKEN, &too_long, "\x07"),
        b"\x1b]7701;launch;t=x\x07".to_vec(),
        b"\x1b]7701;open-url;t=a;u=b;extra\x07".to_vec(),
    ] {
        let (bytes, urls) = run(&[&input]);
        assert!(bytes.is_empty(), "{:?}", String::from_utf8_lossy(&input));
        assert!(urls.is_empty());
    }
}

#[test]
fn passes_other_escape_sequences_through() {
    let input = b"\x1b[31mred\x1b[0m \x1b]0;title\x07 \x1b]77;x\x07 \x1b]7700;y\x07 \x1b";
    let (bytes, urls) = run(&[input]);
    assert_eq!(bytes, input);
    assert!(urls.is_empty());
}

#[test]
fn passes_oversized_sequences_through_raw() {
    let mut input = b"\x1b]7701;open-url;t=".to_vec();
    input.extend(std::iter::repeat_n(b'x', MAX_SEQUENCE + 10));
    input.push(BEL);
    let (bytes, urls) = run(&[&input[..100], &input[100..]]);
    assert_eq!(bytes, input);
    assert!(urls.is_empty());
}

#[test]
fn drops_an_aborted_sequence_but_keeps_what_follows() {
    let input = b"\x1b]7701;open-url;t=x\x1b[1mbold";
    let (bytes, urls) = run(&[input]);
    assert_eq!(bytes, b"\x1b[1mbold");
    assert!(urls.is_empty());
}

#[test]
fn tokens_are_random_and_url_safe() {
    let first = new_token().unwrap();
    assert_eq!(first.len(), 22);
    assert!(
        first
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || byte == b'-' || byte == b'_')
    );
    assert_ne!(first, new_token().unwrap());
}

#[test]
fn every_single_split_point_gives_the_same_result() {
    let mut input = b"pre\x1b[0m ".to_vec();
    input.extend(sequence(TOKEN, "https://claude.ai/login", "\x1b\\"));
    input.extend_from_slice(b" post \x1b]0;t\x07");
    let expected = run(&[&input]);
    assert_eq!(expected.1.len(), 1);
    for split in 0..=input.len() {
        assert_eq!(
            run(&[&input[..split], &input[split..]]),
            expected,
            "split at {split}"
        );
    }
}

fn noise() -> impl Strategy<Value = Vec<u8>> {
    proptest::collection::vec(
        prop_oneof![Just(0x1bu8), Just(b']'), Just(b'7'), Just(BEL), any::<u8>()],
        0..64,
    )
    .prop_filter("must not contain our prefixes", |bytes| {
        let prefixes: [&[u8]; 3] = [PREFIX, b"\x1b]52;", b"\x1bPtmux;"];
        prefixes
            .iter()
            .all(|prefix| !bytes.windows(prefix.len()).any(|window| window == *prefix))
    })
}

proptest! {
    #[test]
    fn chunking_never_changes_the_result(
        before in noise(),
        after in noise(),
        cuts in proptest::collection::vec(any::<prop::sample::Index>(), 0..6),
    ) {
        let mut input = before.clone();
        input.extend(sequence(TOKEN, "https://claude.ai/a?b=c", "\x07"));
        input.extend_from_slice(&after);
        let whole = run(&[&input]);

        let mut points: Vec<usize> = cuts.iter().map(|cut| cut.index(input.len() + 1)).collect();
        points.sort_unstable();
        let mut chunks = Vec::new();
        let mut last = 0;
        for point in points {
            chunks.push(&input[last..point]);
            last = point;
        }
        chunks.push(&input[last..]);
        prop_assert_eq!(run(&chunks), whole.clone());
        prop_assert_eq!(whole.1.len(), 1);
    }
}
