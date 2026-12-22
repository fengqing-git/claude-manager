//! The sound of an app in Linux, played on this computer by the page of one of its windows:
//! which page that is, how much sound may be on its way there, whether the person muted the app
//! (`mute` keeps it) and what Linux is told of all this. The samples only pass through: nothing
//! here logs or keeps them.

pub(crate) mod commands;
pub(super) mod mute;
#[cfg(test)]
mod tests;

use std::collections::{BTreeMap, VecDeque};
use std::time::Duration;

use cm_desktop_wire::{MAX_SOUND_DELAY_MS, SOUND_FRAME_BYTES, SOUND_RATE, WindowId};
use tokio::time::Instant;

pub(crate) use self::mute::follow;

/// Frames a page may be sent beyond what it last reported: half a second.
const MAX_AHEAD: u64 = SOUND_RATE as u64 / 2;
/// Pieces on their way to a page, however short: each is a job for the app's main thread.
/// Linux's own last 20 ms, so of those half as many are [`MAX_AHEAD`].
const MAX_PIECES: usize = 50;
/// A page that far behind gets one more piece after this long, which it reports once it is back,
/// and the next after twice as long each time.
const FIRST_PATIENCE: Duration = Duration::from_millis(500);
const MAX_PATIENCE: Duration = Duration::from_secs(30);
/// Sound counts as over this long after its last piece.
const QUIET_AFTER: Duration = Duration::from_millis(600);
/// What Linux is told until a page measured it.
const USUAL_DELAY_MS: u32 = 120;
/// Linux hears of another delay once it moved this much, this long after it last heard of one.
const DELAY_STEP_MS: u32 = 10;
const DELAY_PACE: Duration = Duration::from_secs(1);

/// A piece of sound as the page that plays it receives it: `[u64 LE position][PCM]`.
#[derive(Debug, PartialEq)]
pub(super) struct Piece {
    /// The number of the frame after its last, on Linux's clock.
    end: u64,
    frames: u64,
    bytes: Vec<u8>,
}

impl Piece {
    pub(super) fn new(position: u64, pcm: &[u8]) -> Self {
        let frames = (pcm.len() / SOUND_FRAME_BYTES) as u64;
        let position_bytes = position.to_le_bytes();
        let mut bytes = Vec::with_capacity(position_bytes.len() + pcm.len());
        bytes.extend_from_slice(&position_bytes);
        bytes.extend_from_slice(pcm);
        Self {
            end: position.saturating_add(frames),
            frames,
            bytes,
        }
    }

    pub(super) fn into_bytes(self) -> Vec<u8> {
        self.bytes
    }
}

/// What Linux is told: whether its sound is played here now, and how late it is heard.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) struct Wish {
    pub(super) wanted: bool,
    pub(super) delay_ms: u32,
}

/// Where a session's sound goes; `C` is what a page takes it on.
pub(super) struct Sound<C> {
    is_muted: bool,
    /// The pages that can play it.
    pages: BTreeMap<WindowId, C>,
    /// The one that does. It stays the same while something sounds: moving on would cut it.
    player: Option<Player>,
    /// When the app counts as quiet unless more comes; `None` once it does.
    quiet_at: Option<Instant>,
    delay_ms: u32,
    told: Option<(Wish, Instant)>,
}

impl<C> Sound<C> {
    pub(super) fn new(is_muted: bool) -> Self {
        Self {
            is_muted,
            pages: BTreeMap::new(),
            player: None,
            quiet_at: None,
            delay_ms: USUAL_DELAY_MS,
            told: None,
        }
    }

    pub(super) fn is_muted(&self) -> bool {
        self.is_muted
    }

    /// The app in Linux makes sound now, and it is heard.
    pub(super) fn is_audible(&self) -> bool {
        self.quiet_at.is_some()
    }

    /// When [`Self::settle`] is due.
    pub(super) fn quiet_at(&self) -> Option<Instant> {
        self.quiet_at
    }

    /// No sound came for a while.
    pub(super) fn settle(&mut self) {
        self.quiet_at = None;
    }

    /// `page` can play sound, from `channel`; one that loaded again starts afresh.
    pub(super) fn attach(&mut self, page: WindowId, channel: C) {
        self.pages.insert(page, channel);
        if self
            .player
            .as_ref()
            .is_none_or(|player| player.page == page)
        {
            self.player = Some(Player::new(page));
        }
    }

    /// `page` closed or loads again. If it was the one playing another takes over, `preferred`
    /// before the rest.
    pub(super) fn detach(&mut self, page: WindowId, preferred: Option<WindowId>) {
        self.pages.remove(&page);
        if self
            .player
            .as_ref()
            .is_some_and(|player| player.page == page)
        {
            let next = preferred
                .filter(|id| self.pages.contains_key(id))
                .or_else(|| self.pages.keys().next().copied());
            self.player = next.map(Player::new);
        }
    }

    /// Before sound that may be the first after a silence: `page`, if it can play, plays it.
    pub(super) fn prefer(&mut self, page: Option<WindowId>) {
        let Some(page) = page.filter(|id| self.pages.contains_key(id)) else {
            return;
        };
        if !self.is_audible()
            && self
                .player
                .as_ref()
                .is_some_and(|player| player.page != page)
        {
            self.player = Some(Player::new(page));
        }
    }

    /// The person's button; false when it changes nothing.
    pub(super) fn mute(&mut self, is_muted: bool) -> bool {
        if self.is_muted == is_muted {
            return false;
        }
        self.is_muted = is_muted;
        self.quiet_at = None;
        true
    }

    /// Where `piece` goes: nowhere while the app is muted or no page can play it, nor while the
    /// page that plays is too far behind, which misses it.
    pub(super) fn route(&mut self, piece: &Piece, now: Instant) -> Option<&C> {
        if self.is_muted {
            return None;
        }
        let player = self.player.as_mut()?;
        self.quiet_at = Some(now + QUIET_AFTER);
        if !player.takes(piece, now) {
            return None;
        }
        self.pages.get(&player.page)
    }

    /// `page` took in the sound before `position`, heard `delay_ms` after it came there.
    pub(super) fn reported(&mut self, page: WindowId, position: u64, delay_ms: u32) {
        if let Some(player) = self.player.as_mut().filter(|player| player.page == page) {
            player.caught_up(position);
            self.delay_ms = delay_ms.min(MAX_SOUND_DELAY_MS);
        }
    }

    /// What to tell Linux now, if it is news there. Linux sends nothing until it is told to.
    pub(super) fn news(&mut self, now: Instant) -> Option<Wish> {
        let wish = Wish {
            wanted: self.player.is_some() && !self.is_muted,
            delay_ms: self.delay_ms,
        };
        let is_news = match &self.told {
            None => wish.wanted,
            Some((told, at)) => {
                told.wanted != wish.wanted
                    || wish.wanted
                        && told.delay_ms.abs_diff(wish.delay_ms) >= DELAY_STEP_MS
                        && now.saturating_duration_since(*at) >= DELAY_PACE
            }
        };
        if !is_news {
            return None;
        }
        self.told = Some((wish, now));
        Some(wish)
    }
}

/// The page that plays, and what is on its way to it.
struct Player {
    page: WindowId,
    /// End and length of each piece it was sent and has not reported, oldest first.
    unreported: VecDeque<(u64, u64)>,
    /// Their lengths together.
    ahead: u64,
    sent_at: Option<Instant>,
    patience: Duration,
}

impl Player {
    fn new(page: WindowId) -> Self {
        Self {
            page,
            unreported: VecDeque::new(),
            ahead: 0,
            sent_at: None,
            patience: FIRST_PATIENCE,
        }
    }

    /// Whether `piece` may be sent, which it then is.
    fn takes(&mut self, piece: &Piece, now: Instant) -> bool {
        if self.ahead + piece.frames > MAX_AHEAD || self.unreported.len() >= MAX_PIECES {
            let is_due = self
                .sent_at
                .is_none_or(|at| now.saturating_duration_since(at) >= self.patience);
            if !is_due {
                return false;
            }
            self.patience = (self.patience * 2).min(MAX_PATIENCE);
        }
        self.sent_at = Some(now);
        self.ahead += piece.frames;
        self.unreported.push_back((piece.end, piece.frames));
        true
    }

    fn caught_up(&mut self, position: u64) {
        let last = self
            .unreported
            .iter()
            .rposition(|(end, _)| *end <= position);
        let taken = last.map_or(0, |last| last + 1);
        for (_, frames) in self.unreported.drain(..taken) {
            self.ahead -= frames;
        }
        self.patience = FIRST_PATIENCE;
    }
}
