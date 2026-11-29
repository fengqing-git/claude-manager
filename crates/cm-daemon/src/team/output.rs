//! A helper's output read the way its program writes it: Claude Code's stream-json (in an
//! account's Linux or on this computer), Codex's, Gemini's and Antigravity's JSON events, or a custom
//! program's plain text. Each says the same things: started, a step, finished.

use cm_proto::{ExitStatus, HostAgentKind, TeamJobItem};

use super::agents::{antigravity, codex, gemini, plain};
use super::stream::{self, Piece, Said};

pub(super) enum Parser {
    Claude(stream::Reader),
    Codex(codex::Reader),
    Gemini(gemini::Reader),
    Antigravity(antigravity::Reader),
    Plain(plain::Reader),
}

impl Parser {
    pub(super) fn claude() -> Self {
        Self::Claude(stream::Reader::default())
    }

    /// Claude Code in an account's Linux, which cannot work without its tools.
    pub(super) fn account_claude() -> Self {
        Self::Claude(stream::Reader::needing_tools())
    }

    pub(super) fn of(kind: HostAgentKind) -> Self {
        match kind {
            HostAgentKind::ClaudeCode => Self::claude(),
            HostAgentKind::Codex => Self::Codex(codex::Reader::default()),
            HostAgentKind::Gemini => Self::Gemini(gemini::Reader::default()),
            HostAgentKind::Antigravity => Self::Antigravity(antigravity::Reader::default()),
            HostAgentKind::Custom | HostAgentKind::Cli => Self::Plain(plain::Reader::default()),
        }
    }

    pub(super) fn push(&mut self, chunk: &[u8]) -> Vec<Said> {
        match self {
            Self::Claude(reader) => reader.push(chunk),
            Self::Codex(reader) => reader.push(chunk),
            Self::Gemini(reader) => reader.push(chunk),
            Self::Antigravity(reader) => reader.push(chunk),
            Self::Plain(reader) => reader.push(chunk),
        }
    }

    /// What the transcript gets of the output read since this was last asked.
    pub(super) fn take_pieces(&mut self) -> Vec<Piece> {
        let items: Vec<TeamJobItem> = match self {
            Self::Claude(reader) => return reader.take_pieces(),
            Self::Codex(reader) => reader.take_items(),
            Self::Gemini(reader) => reader.take_items(),
            Self::Antigravity(reader) => reader.take_items(),
            Self::Plain(reader) => reader.take_items(),
        };
        items.into_iter().map(Piece::Item).collect()
    }

    /// Whether a step has started without ending yet; a pause waits for it.
    pub(super) fn is_mid_step(&self) -> bool {
        match self {
            Self::Claude(reader) => reader.is_mid_step(),
            Self::Codex(reader) => reader.is_mid_step(),
            Self::Gemini(reader) => reader.is_mid_step(),
            Self::Antigravity(reader) => reader.is_mid_step(),
            Self::Plain(_) => false,
        }
    }

    /// What the end of the output says once the program exited: a custom program's report.
    pub(super) fn end(&mut self, exit: ExitStatus) -> Option<Said> {
        match self {
            Self::Plain(reader) => Some(reader.end(exit)),
            Self::Claude(_) | Self::Codex(_) | Self::Gemini(_) | Self::Antigravity(_) => None,
        }
    }

    /// The last error the agent reported in its own events, to tell why it ended.
    pub(super) fn complaint(&self) -> Option<&str> {
        match self {
            Self::Codex(reader) => reader.complaint(),
            Self::Gemini(reader) => reader.complaint(),
            Self::Antigravity(reader) => reader.complaint(),
            Self::Claude(_) | Self::Plain(_) => None,
        }
    }
}
