//! The marker line a wrapped command prints before anything else (`quote` on Unix, `windows`
//! on Windows), read back off the start of its stdout: how to stop the command later.

use super::launch::Leader;

/// `cm-pid:<pid>`, and on Windows `cm-pid:<pid>:<start time>`.
const MARKER: &str = "cm-pid:";
/// The marker line must appear within this much of the start of stdout (shell start-up files
/// may print before it).
const MAX_MARKER_SEARCH: usize = 4096;

/// Takes the marker line off the start of stdout. Returns the leader once it is seen, and the
/// bytes that are output proper; `None` while more is needed.
#[derive(Debug, Default)]
pub(super) struct Marker {
    buffer: Vec<u8>,
    is_done: bool,
    /// Windows' marker carries a start time, and its terminal puts escape sequences ahead of
    /// the marker on its line.
    is_windows: bool,
}

pub(super) enum Seen {
    /// Keep feeding.
    Waiting,
    /// The marker was found (`leader`) or given up on (`None`); `output` is what remains.
    Done {
        leader: Option<Leader>,
        output: Vec<u8>,
    },
    /// After `Done`: everything is output.
    Passed,
}

impl Marker {
    pub(super) fn new(platform: cm_ssh::Platform) -> Self {
        Self {
            is_windows: platform == cm_ssh::Platform::Windows,
            ..Self::default()
        }
    }

    fn leader(&self, text: &[u8]) -> Option<Leader> {
        let text = std::str::from_utf8(text).ok()?;
        let pid = |digits: &str| digits.parse::<u32>().ok().filter(|pid| *pid > 1);
        if self.is_windows {
            let (digits, started) = text.split_once(':')?;
            Some(Leader::Windows {
                pid: pid(digits)?,
                started: started.parse().ok()?,
            })
        } else {
            Some(Leader::Group(pid(text)?))
        }
    }

    pub(super) fn feed(&mut self, chunk: &[u8]) -> Seen {
        if self.is_done {
            return Seen::Passed;
        }
        self.buffer.extend_from_slice(chunk);
        let mut start = 0;
        while let Some(end) = self.buffer[start..].iter().position(|byte| *byte == b'\n') {
            let line = &self.buffer[start..start + end];
            let line = line.strip_suffix(b"\r").unwrap_or(line);
            let at = if self.is_windows {
                line.windows(MARKER.len())
                    .position(|window| window == MARKER.as_bytes())
            } else {
                line.starts_with(MARKER.as_bytes()).then_some(0)
            };
            if let Some(at) = at
                && let Some(leader) = self.leader(&line[at + MARKER.len()..])
            {
                self.is_done = true;
                let mut output = self.buffer[..start + at].to_vec();
                output.extend_from_slice(&self.buffer[start + end + 1..]);
                self.buffer = Vec::new();
                return Seen::Done {
                    leader: Some(leader),
                    output,
                };
            }
            start += end + 1;
        }
        if self.buffer.len() > MAX_MARKER_SEARCH {
            return self.give_up();
        }
        Seen::Waiting
    }

    /// The output ended before the marker: what was held back is output.
    pub(super) fn give_up(&mut self) -> Seen {
        if self.is_done {
            return Seen::Passed;
        }
        self.is_done = true;
        Seen::Done {
            leader: None,
            output: std::mem::take(&mut self.buffer),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn on_windows_the_marker_has_a_start_time_and_may_follow_terminal_escapes() {
        let mut marker = Marker::new(cm_ssh::Platform::Windows);
        let Seen::Done { leader, output } =
            marker.feed(b"\x1b[?25l\x1b]0;title\x07cm-pid:6224:134077968000000000\r\nin pty\r\n")
        else {
            panic!("expected the marker");
        };
        assert_eq!(
            leader,
            Some(Leader::Windows {
                pid: 6224,
                started: 134_077_968_000_000_000
            })
        );
        assert_eq!(output, b"\x1b[?25l\x1b]0;title\x07in pty\r\n");
        let mut unix = Marker::new(cm_ssh::Platform::Unix);
        assert!(matches!(unix.feed(b"\x1b[0mcm-pid:6224\n"), Seen::Waiting));
        let mut without_start = Marker::new(cm_ssh::Platform::Windows);
        assert!(matches!(
            without_start.feed(b"cm-pid:6224\r\n"),
            Seen::Waiting
        ));
    }

    #[test]
    fn finds_the_marker_across_chunks_after_start_up_noise() {
        let mut marker = Marker::default();
        assert!(matches!(marker.feed(b"welcome\ncm-pi"), Seen::Waiting));
        let Seen::Done { leader, output } = marker.feed(b"d:4242\r\nout") else {
            panic!("expected the marker");
        };
        assert_eq!(leader, Some(Leader::Group(4242)));
        assert_eq!(output, b"welcome\nout");
        assert!(matches!(marker.feed(b"more"), Seen::Passed));

        let mut silent = Marker::default();
        assert!(matches!(silent.feed(b"no newline"), Seen::Waiting));
        let Seen::Done {
            leader: None,
            output,
        } = silent.give_up()
        else {
            panic!("expected to give up");
        };
        assert_eq!(output, b"no newline");

        let mut noisy = Marker::default();
        let Seen::Done {
            leader: None,
            output,
        } = noisy.feed(&vec![b'x'; MAX_MARKER_SEARCH + 1])
        else {
            panic!("expected to give up");
        };
        assert_eq!(output.len(), MAX_MARKER_SEARCH + 1);
    }
}
