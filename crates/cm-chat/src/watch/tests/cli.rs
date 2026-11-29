//! A CLI's live area drawn as Ink draws it (erase the last frame's lines, write the next), and
//! a watcher of an 80x24 terminal it draws on.

use std::time::{Duration, Instant};

use crate::conversation::{DialogOption, Observation, TerminalDialog};
use crate::watch::{Interest, QUIET, ScreenFact, ScreenWatcher};

pub const SHORTCUTS: &str = "  ? for shortcuts";

pub const PLAN: &str = "  ⏸ plan mode on (shift+tab to cycle)";

pub fn ms(milliseconds: u64) -> Duration {
    Duration::from_millis(milliseconds)
}

pub fn only(fact: ScreenFact) -> Interest {
    Interest::NONE.with(fact)
}

/// The CLI's live area at the bottom of the screen, under what it printed once.
pub struct Cli {
    pub cols: usize,
    pub frame: Vec<String>,
}
impl Cli {
    pub fn new(cols: usize) -> Self {
        Self {
            cols,
            frame: Vec::new(),
        }
    }

    pub fn erase(&self) -> String {
        match self.frame.len() {
            0 => String::new(),
            lines => format!(
                "{}\u{1b}[2K\u{1b}[G",
                "\u{1b}[2K\u{1b}[1A".repeat(lines - 1)
            ),
        }
    }

    /// Draws the next frame where the last one was.
    pub fn draw(&mut self, frame: Vec<String>) -> Vec<u8> {
        let erase = self.erase();
        self.frame = frame;
        format!("{erase}{}", self.frame.join("\r\n")).into_bytes()
    }

    /// Prints `lines` once above the live area, which is drawn again under them.
    pub fn print(&mut self, lines: &[&str]) -> Vec<u8> {
        let erase = self.erase();
        let frame = std::mem::take(&mut self.frame);
        let mut bytes = format!("{erase}{}\r\n", lines.join("\r\n")).into_bytes();
        bytes.extend(self.draw(frame));
        bytes
    }

    pub fn rule(&self) -> String {
        "─".repeat(self.cols)
    }

    pub fn prompt(&self, input: &str, footer: &str) -> Vec<String> {
        vec![
            self.rule(),
            format!("❯ {input}"),
            self.rule(),
            footer.to_owned(),
        ]
    }

    pub fn effort_dialog(&self, level: &str) -> Vec<String> {
        [
            self.rule().as_str(),
            " Change effort level?",
            " Your next response will be slower and use more tokens",
            "",
            &format!(" ❯ 1. Yes, switch to {level}"),
            "   2. No, go back",
            "",
            " Enter to confirm · Esc to cancel",
        ]
        .map(str::to_owned)
        .to_vec()
    }
}

pub fn effort_dialog(level: &str) -> Option<TerminalDialog> {
    Some(TerminalDialog {
        title: "Change effort level?".to_owned(),
        options: vec![
            DialogOption {
                number: 1,
                text: format!("Yes, switch to {level}"),
            },
            DialogOption {
                number: 2,
                text: "No, go back".to_owned(),
            },
        ],
    })
}

pub const MODEL_DIALOG: [&str; 12] = [
    " Select model",
    " Switch between Claude models. Your pick becomes the default for new sessions.",
    "",
    " ❯ 1. Default (recommended) ✔  Opus 5.5 · Best for everyday, complex tasks",
    "   2. Opus 5.5                 For complex work and everyday tasks",
    "   3. Sonnet 5.5               Most efficient for simpler tasks",
    "   4. Fable 5.2                For your toughest challenges",
    "   5. Haiku 5.5                Fastest for quick answers",
    "",
    " ◐ Medium effort (default) ←/→ to adjust",
    "",
    " Enter to set as default · s to use this session only · Esc to cancel",
];

/// A watcher of an 80x24 terminal where the CLI has printed a little and drawn its box.
pub fn started(interest: Interest, footer: &str) -> (ScreenWatcher, Cli, Instant) {
    let start = Instant::now();
    let mut watcher = ScreenWatcher::new(80, 24).expect("a valid size");
    let mut cli = Cli::new(80);
    watcher.feed(start, b"Welcome\r\n\r\n");
    let frame = cli.prompt("", footer);
    watcher.feed(start, &cli.draw(frame));
    watcher.set_interest(start, interest);
    (watcher, cli, start)
}

/// Feeds `bytes` at `at` and polls once the output has paused.
pub fn quiet_after(watcher: &mut ScreenWatcher, at: Instant, bytes: &[u8]) -> Vec<Observation> {
    watcher.feed(at, bytes);
    watcher.poll(at + QUIET)
}
