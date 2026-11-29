use base64::engine::general_purpose::STANDARD;
use proptest::prelude::*;

use super::clipboard::MAX_CLIPBOARD_TEXT;
use super::*;

const TOKEN: &str = "c2Vzc2lvbi10b2tlbi0x";

#[derive(Debug, Default, Clone, PartialEq, Eq)]
struct Run {
    output: Vec<u8>,
    urls: Vec<Url>,
    copies: Vec<(String, Vec<u8>)>,
}

fn run(chunks: &[&[u8]]) -> Run {
    let mut interceptor = OscInterceptor::new(TOKEN.into());
    let mut out = Vec::new();
    for chunk in chunks {
        interceptor.feed(chunk, &mut out);
    }
    interceptor.finish(&mut out);
    let mut run = Run::default();
    for item in out {
        match item {
            Filtered::Output(chunk) => run.output.extend_from_slice(&chunk),
            Filtered::OpenUrl(url) => run.urls.push(url),
            Filtered::Clipboard(write) => run.copies.push((write.text, write.raw.to_vec())),
        }
    }
    run
}

fn osc52(text: &str, terminator: &str) -> Vec<u8> {
    format!("\x1b]52;c;{}{terminator}", STANDARD.encode(text)).into_bytes()
}

fn tmux(text: &str, inner_st: bool) -> Vec<u8> {
    let terminator = if inner_st { "\x1b\x1b\\" } else { "\x07" };
    format!(
        "\x1bPtmux;\x1b\x1b]52;c;{}{terminator}\x1b\\",
        STANDARD.encode(text)
    )
    .into_bytes()
}

fn around(sequence: &[u8]) -> Vec<u8> {
    [b"before ".as_slice(), sequence, b" after"].concat()
}

#[test]
fn takes_writes_out_and_keeps_their_bytes() {
    for sequence in [
        osc52("npm test", "\x07"),
        osc52("npm test", "\x1b\\"),
        tmux("npm test", false),
        tmux("npm test", true),
    ] {
        let result = run(&[&around(&sequence)]);
        assert_eq!(result.output, b"before  after");
        assert_eq!(result.copies, [("npm test".to_owned(), sequence.clone())]);
        assert!(result.urls.is_empty());
    }
}

#[test]
fn keeps_unicode_and_wrapped_base64() {
    let text = "第一行\n第二行\t✓";
    let wrapped = STANDARD
        .encode(text)
        .as_bytes()
        .chunks(8)
        .map(|line| String::from_utf8_lossy(line).into_owned())
        .collect::<Vec<_>>()
        .join("\n");
    let sequence = format!("\x1b]52;;{wrapped}\x07").into_bytes();
    let result = run(&[&sequence]);
    assert_eq!(result.copies, [(text.to_owned(), sequence)]);
    assert!(result.output.is_empty());
}

#[test]
fn removes_queries_without_answering_them() {
    for query in [
        b"\x1b]52;c;?\x07".as_slice(),
        b"\x1b]52;c;?\x1b\\",
        b"\x1b]52;?\x07",
        b"\x1b]52;;?\x07",
        b"\x1bPtmux;\x1b\x1b]52;c;?\x07\x1b\\",
    ] {
        let result = run(&[&around(query)]);
        assert_eq!(result.output, b"before  after", "{query:?}");
        assert!(result.copies.is_empty());
    }
}

#[test]
fn leaves_writes_it_cannot_take_unchanged() {
    let nul = format!("\x1b]52;c;{}\x07", STANDARD.encode("a\0b"));
    let escape = format!("\x1b]52;c;{}\x07", STANDARD.encode("\x1b]0;x\x07"));
    let inputs: [&[u8]; 7] = [
        b"\x1b]52;c;!!!\x07",
        b"\x1b]52;c;a;b\x07",
        b"\x1b]52;c;/w==\x07",
        b"\x1b]52;c;\x07",
        b"\x1b]52;zz;aGk=\x07",
        nul.as_bytes(),
        escape.as_bytes(),
    ];
    for input in inputs {
        let input = around(input);
        let result = run(&[&input]);
        assert_eq!(
            result.output,
            input,
            "{:?}",
            String::from_utf8_lossy(&input)
        );
        assert!(result.copies.is_empty());
    }
}

#[test]
fn leaves_other_sequences_alone() {
    let input = b"\x1b]0;title\x07\x1b]8;;https://a.b/\x1b\\link\x1b]8;;\x1b\\ \
        \x1b]5;x\x07 \x1b]520;aGk=\x07 \x1b]5200;x\x07 \x1bP1$r0m\x1b\\ \x1bPtmux;\x1b\x1b]0;t\x07\x1b\\ \x1b";
    let result = run(&[input]);
    assert_eq!(result.output, input);
    assert!(result.copies.is_empty());
}

#[test]
fn passes_aborted_and_malformed_sequences_through() {
    // An ESC that is not part of ST ends the sequence for the terminal, too.
    let aborted = b"\x1b]52;c;aGk=\x1b[1mbold";
    assert_eq!(run(&[aborted]).output, aborted);
    // A broken tmux wrapper never turns into a plain write.
    let broken = b"\x1bPtmux;\x1b\x1b]52;c;aGk=\x07nope";
    let result = run(&[broken]);
    assert_eq!(result.output, broken);
    assert!(result.copies.is_empty());
}

#[test]
fn login_links_still_work_next_to_copies() {
    let mut input = osc52("one", "\x07");
    input.extend(
        format!(
            "\x1b]7701;open-url;t={TOKEN};u={}\x07",
            URL_SAFE_NO_PAD.encode("https://claude.ai/login")
        )
        .into_bytes(),
    );
    input.extend(osc52("two", "\x1b\\"));
    let result = run(&[&input]);
    assert!(result.output.is_empty());
    assert_eq!(result.urls.len(), 1);
    let texts: Vec<&str> = result
        .copies
        .iter()
        .map(|(text, _)| text.as_str())
        .collect();
    assert_eq!(texts, ["one", "two"]);
}

#[test]
fn every_single_split_point_gives_the_same_result() {
    let mut input = b"pre\x1b[0m ".to_vec();
    input.extend(osc52("hello, world", "\x1b\\"));
    input.extend_from_slice(b" mid ");
    input.extend(tmux("tmux text", true));
    input.extend_from_slice(b" \x1b]52;c;?\x07 post \x1b]0;t\x07");
    let expected = run(&[&input]);
    assert_eq!(expected.copies.len(), 2);
    assert_eq!(expected.output, b"pre\x1b[0m  mid   post \x1b]0;t\x07");
    for split in 0..=input.len() {
        assert_eq!(
            run(&[&input[..split], &input[split..]]),
            expected,
            "split at {split}"
        );
    }
}

#[test]
fn takes_the_longest_write_in_pieces() {
    let text = "x".repeat(MAX_CLIPBOARD_TEXT);
    let sequence = osc52(&text, "\x07");
    let chunks: Vec<&[u8]> = sequence.chunks(32 * 1024).collect();
    let result = run(&chunks);
    assert!(result.output.is_empty());
    assert_eq!(result.copies.len(), 1);
    assert_eq!(result.copies[0].0.len(), MAX_CLIPBOARD_TEXT);
}

#[test]
fn passes_oversized_writes_through_without_holding_them() {
    let text = "x".repeat(MAX_CLIPBOARD_TEXT + 4096);
    let input = around(&osc52(&text, "\x07"));
    let mut interceptor = OscInterceptor::new(TOKEN.into());
    let mut out = Vec::new();
    let mut held_most = 0;
    for chunk in input.chunks(16 * 1024) {
        interceptor.feed(chunk, &mut out);
        held_most = held_most.max(interceptor.pending.len());
    }
    interceptor.finish(&mut out);
    assert!(held_most <= MAX_CLIPBOARD_TEXT.div_ceil(3) * 4 + 64);
    let output: Vec<u8> = out
        .into_iter()
        .flat_map(|item| match item {
            Filtered::Output(bytes) => bytes.to_vec(),
            other => panic!("unexpected {other:?}"),
        })
        .collect();
    assert_eq!(output, input);
}

#[test]
fn an_unterminated_write_is_released_at_the_end() {
    let input = b"\x1b]52;c;aGVsbG8";
    let result = run(&[input]);
    assert_eq!(result.output, input);
    assert!(result.copies.is_empty());
}

fn noise() -> impl Strategy<Value = Vec<u8>> {
    proptest::collection::vec(
        prop_oneof![
            Just(0x1bu8),
            Just(b']'),
            Just(b'5'),
            Just(b'2'),
            Just(b';'),
            Just(BEL),
            Just(b'\\'),
            any::<u8>()
        ],
        0..64,
    )
}

proptest! {
    #[test]
    fn chunking_never_changes_the_result(
        before in noise(),
        after in noise(),
        text in "[a-z\u{4e00}-\u{4e10} \n]{1,40}",
        cuts in proptest::collection::vec(any::<prop::sample::Index>(), 0..6),
    ) {
        let mut input = before.clone();
        input.extend(osc52(&text, "\x07"));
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
        prop_assert_eq!(run(&chunks), whole);
    }

    #[test]
    fn output_is_never_lost_or_invented(input in proptest::collection::vec(
        prop_oneof![Just(0x1bu8), Just(b']'), Just(b'5'), Just(b'2'), Just(b';'), Just(b'c'),
            Just(b'P'), Just(BEL), Just(b'\\'), Just(b'Y'), Just(b'Q'), Just(b'='), any::<u8>()],
        0..200,
    )) {
        // Whatever is not taken out comes through in order, and what is taken out is a
        // complete sequence from the input.
        let result = run(&[&input]);
        let mut rest = input.iter();
        prop_assert!(result.output.iter().all(|byte| rest.any(|candidate| candidate == byte)));
        let taken: usize = result.copies.iter().map(|(_, raw)| raw.len()).sum();
        prop_assert!(result.output.len() + taken <= input.len());
        for (_, raw) in &result.copies {
            prop_assert!(input.windows(raw.len()).any(|window| window == raw.as_slice()));
        }
    }
}
