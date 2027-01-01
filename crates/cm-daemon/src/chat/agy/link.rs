//! The way to the conversation's program: a relay in the bridge's role of the host, which starts
//! a keeper in Linux and passes on what either says (`guest/agy/relay.py`). The keeper has the
//! program, and stays while no relay is there, so the way may break and open again under it.

use std::ops::ControlFlow;
use std::time::Duration;

use bytes::Bytes;
use serde_json::{Value, json};
use tokio::sync::mpsc;
use tokio::time::Instant;
use tokio_util::sync::CancellationToken;

use super::programs::{Slot, Standing};
use super::wire::{Heard, Wire, word};
use crate::chat::follow::LineFollower;
use crate::chat::recovery::Breakage;
use crate::chat_host::{Host, Owned};
use crate::runtime::SessionInput;

/// A way that broke after that long was a good one: the next is opened at once again.
const LASTING: Duration = Duration::from_secs(30);

/// How the conversation's program fares.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Stage {
    /// None runs; one is on its way, or will not come.
    Down,
    /// A relay was opened to start one.
    Starting,
    Up,
    /// It was told to end, or ended, and its keeper goes.
    Ending(Then),
    /// None runs, and none is needed before something is to be said to it.
    Resting,
}

/// What follows the end of a program.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Then {
    /// It rests until something is said.
    Rest,
    /// It ended though nobody wanted that: another one goes on.
    Again(Breakage),
    /// The conversation is over, or let go.
    Over,
}

/// A relay's role.
struct Way {
    generation: u64,
    lines: LineFollower,
    /// What it is given, in order; nobody waits for it to take that.
    input: mpsc::UnboundedSender<SessionInput>,
    /// Ended with the way.
    stop: CancellationToken,
    /// Its program and `init` were written.
    is_greeted: bool,
    /// The keeper answered, then.
    joined: Option<Instant>,
}

impl Way {
    fn new(owned: Owned) -> Self {
        let Owned {
            generation,
            input: role,
            stop,
        } = owned;
        let (input, mut given) = mpsc::unbounded_channel();
        tokio::spawn(async move {
            while let Some(next) = given.recv().await {
                if role.send(next).await.is_err() {
                    break;
                }
            }
        });
        Self {
            generation,
            lines: LineFollower::new(generation),
            input,
            stop,
            is_greeted: false,
            joined: None,
        }
    }

    fn write(&self, line: Bytes) {
        let _ = self.input.send(SessionInput::Data(line));
    }
}

impl Drop for Way {
    fn drop(&mut self) {
        self.stop.cancel();
    }
}

pub(super) struct Link {
    pub(super) stage: Stage,
    way: Option<Way>,
    wire: Wire,
    /// The program's place among those of the account, for as long as it runs.
    pub(super) slot: Option<Slot>,
    /// Whom the account's agent worked as when the program began.
    pub(super) works_as: u64,
    /// The engine knows that somebody else is signed in since.
    pub(super) is_known_outdated: bool,
    /// A keeper may be there.
    is_kept: bool,
    /// How often a way broke since one lasted.
    pub(super) tries: u32,
    /// The keeper knows that nothing is done.
    is_still: bool,
    /// The last line that began a turn.
    began: Option<u64>,
}

impl Default for Link {
    fn default() -> Self {
        Self {
            stage: Stage::Down,
            way: None,
            wire: Wire::default(),
            slot: None,
            works_as: 0,
            is_known_outdated: false,
            is_kept: false,
            tries: 0,
            is_still: false,
            began: None,
        }
    }
}

/// A batch of lines.
pub(super) struct Read {
    pub(super) heard: Vec<Heard>,
    /// One after them never came, or is lost: the way is to be opened again.
    pub(super) is_broken: bool,
}

impl Link {
    /// A relay is there to start a program.
    pub(super) fn begin(&mut self, owned: Owned, slot: Slot, works_as: u64) {
        *self = Self {
            stage: Stage::Starting,
            way: Some(Way::new(owned)),
            slot: Some(slot),
            works_as,
            // One of before may still be there, until this one ends it.
            is_kept: self.is_kept,
            ..Self::default()
        };
    }

    /// To a relay that has no program.
    pub(super) fn to_ask(owned: Owned) -> Self {
        Self {
            way: Some(Way::new(owned)),
            ..Self::default()
        }
    }

    /// Another relay is there for the same program, or for the same want of one.
    pub(super) fn reopen(&mut self, owned: Owned) {
        self.is_still = false;
        self.way = Some(Way::new(owned));
    }

    pub(super) fn has_way(&self) -> bool {
        self.way.is_some()
    }

    pub(super) fn is_of(&self, generation: u64) -> bool {
        let way = self.way.as_ref();
        way.is_some_and(|way| way.generation == generation)
    }

    /// Whether the keeper hears what it is told now.
    pub(super) fn is_joined(&self) -> bool {
        self.way.as_ref().is_some_and(|way| way.joined.is_some())
    }

    /// Whether the relay has yet to be given its program.
    pub(super) fn is_new(&self) -> bool {
        self.way.as_ref().is_some_and(|way| !way.is_greeted)
    }

    /// The keeper's name for the program that runs, and the last of its lines that was read; none
    /// before the keeper answered.
    pub(super) fn run(&self) -> Option<(&str, u64)> {
        Some((self.wire.run()?, self.wire.read()))
    }

    pub(super) fn is_up(&self) -> bool {
        self.stage == Stage::Up
    }

    /// Whether a program runs or is about to, and nothing ends it.
    pub(super) fn is_wanted(&self) -> bool {
        matches!(self.stage, Stage::Starting | Stage::Up)
    }

    pub(super) fn is_ending(&self) -> bool {
        matches!(self.stage, Stage::Ending(_))
    }

    pub(super) fn greet(&mut self, opening: [String; 2]) {
        self.is_kept = true;
        if let Some(way) = &mut self.way {
            way.is_greeted = true;
            for line in opening {
                way.write(line.into());
            }
        }
    }

    /// Nothing more is asked of a relay that has no program: it goes once it is through.
    pub(super) fn finish(&mut self) {
        if let Some(way) = &mut self.way {
            way.joined = None;
            let _ = way.input.send(SessionInput::Eof);
        }
    }

    /// The keeper is there: it is given what it did not take before, where that `may_go`.
    pub(super) fn joined(&mut self, may_go: bool) {
        let is_beginning = self.is_beginning();
        if let Some(way) = &mut self.way {
            way.joined = Some(Instant::now());
            if may_go && is_beginning {
                // It looks first who else has the conversation open, and may not have heard this
                // before the way broke.
                way.write(turn(true));
            }
            for line in self.wire.untaken().filter(|_| may_go) {
                way.write(line);
            }
        }
        if self.is_ending() {
            self.tell(&json!({ "type": "end" }));
        }
    }

    /// One line for the program, over whatever way there is or will be; whether it `begins` a turn.
    pub(super) fn give(&mut self, line: &Value, begins: bool) {
        self.is_still = false;
        let line = self.wire.give(line);
        if begins {
            self.began = Some(self.wire.sent());
        }
        self.write(line);
    }

    /// Whether a turn is to begin whose line the keeper has not taken yet.
    pub(super) fn is_beginning(&self) -> bool {
        self.began.is_some_and(|line| self.wire.is_untaken(line))
    }

    /// Whether the keeper took the last turn it was given.
    pub(super) fn has_begun(&self) -> bool {
        self.began.is_some() && !self.is_beginning()
    }

    /// Something was said: a turn `begins` with it, or it is for the one that runs.
    pub(super) fn tell_turn(&self, begins: bool) {
        self.write(turn(begins));
    }

    /// A line for the keeper itself, its newline included; lost where it is not there.
    pub(super) fn write(&self, line: Bytes) {
        if let Some(way) = self.way.as_ref().filter(|way| way.joined.is_some()) {
            way.write(line);
        }
    }

    pub(super) fn tell(&self, message: &Value) {
        self.write(word(message));
    }

    /// Nothing is done from now on: the keeper looks whether another program writes in the
    /// conversation, until the next line for this one.
    pub(super) fn stands_still(&mut self) {
        if !std::mem::replace(&mut self.is_still, true) {
            self.tell(&json!({ "type": "still" }));
        }
    }

    /// The program and what it runs are to end, once the keeper did what it was told before.
    pub(super) fn end_program(&mut self, then: Then) {
        self.stage = Stage::Ending(then);
        self.tell(&json!({ "type": "end" }));
    }

    pub(super) fn drop_way(&mut self) {
        let joined = self.way.take().and_then(|way| way.joined);
        if joined.is_some_and(|joined| joined.elapsed() >= LASTING) {
            self.tries = 0;
        }
    }

    /// The keeper said that it goes, or that there is none.
    pub(super) fn is_gone(&mut self) {
        self.is_kept = false;
    }

    /// No program runs any more: its place is free.
    pub(super) fn is_down(&mut self, stage: Stage) {
        self.stage = stage;
        self.way = None;
        self.slot = None;
    }

    /// What there is to end that nobody can be told of here: the place of the program that may
    /// still run.
    pub(super) fn take_left(&mut self) -> Option<Option<Slot>> {
        std::mem::take(&mut self.is_kept).then(|| {
            let slot = self.slot.take();
            slot.inspect(|slot| slot.stands(Standing::Moving))
        })
    }

    /// What it wrote before `until` that nobody read yet; `Break` once there is no more.
    pub(super) async fn read(&mut self, host: &Host, until: u64) -> ControlFlow<(), Read> {
        let Some(way) = &mut self.way else {
            return ControlFlow::Break(());
        };
        let lines = way.lines.read(host, until).await;
        let mut read = Read {
            heard: Vec::with_capacity(lines.len()),
            is_broken: way.lines.lost > 0,
        };
        if lines.is_empty() && !read.is_broken {
            return ControlFlow::Break(());
        }
        for (_, line) in lines {
            if read.is_broken {
                break;
            }
            match self.wire.hear(&line) {
                Heard::Nothing => {}
                Heard::Gap => read.is_broken = true,
                one => read.heard.push(one),
            }
        }
        if let Some(line) = self.wire.acknowledge() {
            self.write(line);
        }
        ControlFlow::Continue(read)
    }
}

fn turn(begins: bool) -> Bytes {
    word(&json!({ "type": "turn", "begins": begins }))
}
