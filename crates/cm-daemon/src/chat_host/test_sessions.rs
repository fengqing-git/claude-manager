//! Made-up terminal sessions for the tests: what a CLI prints, and how reads cut it.

use super::screen::TerminalSize;

pub(super) fn size(cols: u16, rows: u16) -> TerminalSize {
    TerminalSize::new(cols, rows).unwrap()
}

/// What the program printed and the terminal's size changes, as a log is given them.
#[derive(Debug, Clone)]
pub(super) enum Given {
    Output(Vec<u8>),
    Resize(TerminalSize),
}

/// xorshift, for reproducible sessions without another dependency.
struct Random(u64);

impl Random {
    fn below(&mut self, below: usize) -> usize {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        usize::try_from(self.0 % below as u64).unwrap()
    }

    fn pick<'a>(&mut self, words: &[&'a str]) -> &'a str {
        words[self.below(words.len())]
    }
}

const WORDS: [&str; 14] = [
    "hello",
    "世界",
    "😀",
    "👍🏽",
    "❤\u{fe0f}",
    "e\u{301}",
    "思考中…",
    "·",
    "─────",
    "⏵⏵ accept edits",
    "🇹🇼",
    "中文字",
    "a",
    "\t",
];

pub(super) const SIZES: [(u16, u16); 4] = [(40, 10), (30, 8), (60, 12), (41, 9)];

/// A program's writes, drawn the ways a CLI draws: styled lines, wide characters and emoji,
/// lines that wrap, redraws over earlier rows, saved cursors, erased colored cells, input
/// modes and the alternate screen; with `is_resized`, a resize now and then.
pub(super) fn session(seed: u64, writes: usize, is_resized: bool) -> Vec<Given> {
    let mut random = Random(seed.max(1));
    let mut given = Vec::new();
    let mut is_alternate = false;
    for turn in 0..writes {
        let word = random.pick(&WORDS);
        let write = match random.below(10) {
            0..=2 => {
                let words: Vec<&str> = (0..random.below(6)).map(|_| random.pick(&WORDS)).collect();
                format!(
                    "\x1b[3{}m{word}\x1b[m {}\r\n",
                    random.below(8),
                    words.join(" ")
                )
            }
            3 => format!("{}\r\n", format!("{word} long ").repeat(random.below(20))),
            4 => format!(
                "\x1b[2K\x1b[1A\x1b[2K\x1b[G\x1b[38;2;215;119;87m✻\x1b[39m · {word} ({turn}s)"
            ),
            5 => format!(
                "\x1b7\x1b[{};{}H\x1b[7m{word}\x1b[27m\x1b8",
                random.below(10) + 1,
                random.below(30) + 1
            ),
            6 => format!(
                "\x1b[44m{word}\x1b[K\x1b[m\r\n{}中\r\n",
                "x".repeat(random.below(45))
            ),
            7 => random
                .pick(&[
                    "\x1b[?2004h",
                    "\x1b[?2004l",
                    "\x1b[?1002h\x1b[?1006h",
                    "\x1b[?1002l",
                    "\x1b[?25l",
                    "\x1b[?25h\x1b[1m",
                ])
                .to_owned(),
            8 => {
                is_alternate = !is_alternate;
                if is_alternate {
                    format!("\x1b[?1049h\x1b[H\x1b[2J\x1b[3;3H{word} full screen")
                } else {
                    "\x1b[?1049l".to_owned()
                }
            }
            _ => format!("\r\n> {word}"),
        };
        given.push(Given::Output(write.into_bytes()));
        if is_resized && random.below(20) == 0 {
            let (cols, rows) = SIZES[random.below(SIZES.len())];
            given.push(Given::Resize(size(cols, rows)));
        }
    }
    given
}

/// The same output read in pieces of 1 to `largest` bytes, which cut characters and escape
/// sequences anywhere and join the program's writes, with each resize where it was.
pub(super) fn reads(given: &[Given], seed: u64, largest: usize) -> Vec<Given> {
    let mut random = Random(seed.max(1));
    let mut cut = Vec::new();
    let mut pending: Vec<u8> = Vec::new();
    let mut flush = |pending: &mut Vec<u8>, cut: &mut Vec<Given>| {
        let mut rest = pending.as_slice();
        while !rest.is_empty() {
            let (piece, after) = rest.split_at((random.below(largest) + 1).min(rest.len()));
            cut.push(Given::Output(piece.to_vec()));
            rest = after;
        }
        pending.clear();
    };
    for item in given {
        match item {
            Given::Output(bytes) => pending.extend_from_slice(bytes),
            Given::Resize(size) => {
                flush(&mut pending, &mut cut);
                cut.push(Given::Resize(*size));
            }
        }
    }
    flush(&mut pending, &mut cut);
    cut
}
