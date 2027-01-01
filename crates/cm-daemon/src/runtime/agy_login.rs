//! The official `agy login` while somebody signs in with it, in the account's Linux or a
//! simulated one. What it prints lets somebody in: nothing here is ever logged, and nothing has
//! a `Debug`.

use bytes::Bytes;
use secrecy::SecretString;
use tokio::sync::mpsc;
use tokio_util::sync::{CancellationToken, DropGuard};

/// Pieces queued each way.
const DEPTH: usize = 16;

/// How the person gets back from Google's page.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum AgyLoginWay {
    /// The page goes back to the program by itself.
    Browser,
    /// It shows a code, which the program waits for.
    Code,
}

pub(crate) enum AgySaid {
    Stdout(Bytes),
    Stderr(Bytes),
    /// Always the last.
    Ended {
        is_signed_in: bool,
    },
}

/// Dropped, the program ends.
pub(crate) struct AgyLogin {
    pub(crate) said: mpsc::Receiver<AgySaid>,
    /// A line each.
    pub(crate) lines: mpsc::Sender<SecretString>,
    /// Once the program is gone, however it ended.
    pub(crate) gone: CancellationToken,
    _given_up: DropGuard,
}

/// The other side of an [`AgyLogin`].
pub(super) struct AgyLoginEnds {
    pub(super) said: mpsc::Sender<AgySaid>,
    pub(super) lines: mpsc::Receiver<SecretString>,
    pub(super) given_up: CancellationToken,
    /// To be kept until the program is gone.
    pub(super) runs: DropGuard,
}

impl AgyLogin {
    pub(super) fn new() -> (Self, AgyLoginEnds) {
        let (tell, said) = mpsc::channel(DEPTH);
        let (lines, given) = mpsc::channel(DEPTH);
        let (given_up, gone) = (CancellationToken::new(), CancellationToken::new());
        let ends = AgyLoginEnds {
            said: tell,
            lines: given,
            given_up: given_up.clone(),
            runs: gone.clone().drop_guard(),
        };
        let login = Self {
            said,
            lines,
            gone,
            _given_up: given_up.drop_guard(),
        };
        (login, ends)
    }
}
