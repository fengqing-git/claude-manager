//! One stream an app plays: the samples it sent ahead, asking it for more as they are played,
//! and starting, pausing and running dry as PulseAudio's streams do.

use std::collections::VecDeque;

use pulseaudio::protocol::stream::BufferAttr;

use super::mix::{Format, Gains};
use super::{BLOCK_FRAMES, CHANNELS};

/// The most one stream may have waiting, in bytes.
const MAX_LENGTH: usize = 1 << 20;
/// What an app that leaves it to the server gets, in frames: a quarter of a second.
const DEFAULT_TARGET: usize = 12_000;
/// How much more an app may have waiting each time it was late, in frames, and up to how much.
const MORE_AHEAD: usize = 2 * BLOCK_FRAMES;
const MOST_AHEAD: usize = 15 * BLOCK_FRAMES;
/// `BufferAttr`'s "up to the server".
const UNSET: u32 = u32::MAX;

/// How an app's next samples relate to those it sent (`pa_seek_mode`).
const SEEK_RELATIVE: u8 = 0;
const SEEK_ABSOLUTE: u8 = 1;
const SEEK_RELATIVE_ON_READ: u8 = 2;

/// What the app is told after its stream was touched.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Told {
    /// Playing began, or began again.
    Started,
    /// It ran dry at this offset.
    Underflow(i64),
    /// It sent more than it may have waiting.
    Overflow,
    /// All it had sent has been played (`drain` asked for it).
    Drained(u32),
    /// This many bytes more, please.
    Request(u32),
}

pub(super) struct Stream {
    format: Format,
    gains: Gains,
    waiting: VecDeque<u8>,
    limits: Limits,
    is_corked: bool,
    /// Waits until enough is there to start: at first, and after running dry.
    is_filling: bool,
    /// It ran dry although its app had not paused it, nor said that this was all.
    was_late: bool,
    /// Bytes asked for and not received yet; below zero, what came unasked. Apps count on that:
    /// they send whole buffers, and as much less later.
    asked: i64,
    progress: Progress,
    drain: Option<u32>,
}

/// In bytes, as its app counts them.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub(super) struct Progress {
    pub written: i64,
    pub played: i64,
    /// Played since it last started.
    pub playing_for: u64,
    /// Missed since it last ran dry.
    pub dry_for: u64,
}

/// Its buffer, in bytes of whole frames.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct Limits {
    max: usize,
    target: usize,
    start: usize,
    request: usize,
}

impl Limits {
    /// What the app asked for, made to fit: at least two blocks and two of its own requests
    /// ahead, so that an app a little late is not heard.
    fn new(attr: &BufferAttr, frame: usize) -> Self {
        let whole = |bytes: usize| bytes / frame * frame;
        let asked = |value: u32| (value != UNSET).then_some(value as usize);
        let largest = whole(MAX_LENGTH);
        let max = asked(attr.max_length)
            .map_or(largest, whole)
            .clamp(8 * BLOCK_FRAMES * frame, largest);
        let target = asked(attr.target_length).unwrap_or(DEFAULT_TARGET * frame);
        let request = asked(attr.minimum_request_length)
            .unwrap_or(target / 4)
            .clamp(frame, max / 8);
        let request = whole(request);
        let target = whole(target)
            .max(2 * BLOCK_FRAMES * frame + 2 * request)
            .min(max);
        let latest_start = target + frame - request;
        let start =
            asked(attr.pre_buffering).map_or(latest_start, |start| whole(start).min(latest_start));
        Self {
            max,
            target,
            start,
            request,
        }
    }
}

impl Stream {
    pub fn new(format: Format, gains: Gains, attr: &BufferAttr, is_corked: bool) -> Self {
        let limits = Limits::new(attr, format.bytes() * gains.channels());
        Self {
            format,
            gains,
            waiting: VecDeque::new(),
            limits,
            is_corked,
            is_filling: true,
            was_late: false,
            asked: limits.target as i64,
            progress: Progress::default(),
            drain: None,
        }
    }

    fn frame(&self) -> usize {
        self.format.bytes() * self.gains.channels()
    }

    /// The buffer it was given, as the app is told.
    pub fn attr(&self) -> BufferAttr {
        let word = |bytes: usize| bytes as u32;
        BufferAttr {
            max_length: word(self.limits.max),
            target_length: word(self.limits.target),
            pre_buffering: word(self.limits.start),
            minimum_request_length: word(self.limits.request),
            fragment_size: 0,
        }
    }

    /// Bytes the app may send at once when its stream is made.
    pub fn first_request(&self) -> u32 {
        self.limits.target as u32
    }

    pub fn set_attr(&mut self, attr: &BufferAttr, told: &mut Vec<Told>) {
        self.limits = Limits::new(attr, self.frame());
        self.ask(told);
    }

    pub fn is_playing(&self) -> bool {
        !self.is_corked && !self.is_filling
    }

    pub fn progress(&self) -> Progress {
        self.progress
    }

    pub fn write(&mut self, bytes: &[u8], offset: i64, seek: u8, told: &mut Vec<Told>) {
        // PulseAudio's own library counts a leap from where it was as sent, too.
        let leap = if seek == SEEK_RELATIVE { offset } else { 0 };
        let sent = leap.saturating_add(bytes.len() as i64);
        self.asked = self.asked.saturating_sub(sent);
        if !self.seek(offset, seek) {
            told.push(Told::Overflow);
            return;
        }
        // Whatever is not whole frames would swap the channels from then on.
        let bytes = &bytes[..bytes.len() / self.frame() * self.frame()];
        if self.waiting.len() + bytes.len() > self.limits.max {
            told.push(Told::Overflow);
            return;
        }
        self.waiting.extend(bytes);
        self.progress.written += bytes.len() as i64;
        self.start_when_ready(told);
    }

    /// Moves the place the next samples go to, over silence or over samples sent before.
    fn seek(&mut self, offset: i64, mode: u8) -> bool {
        let from = match mode {
            SEEK_RELATIVE => self.progress.written,
            SEEK_ABSOLUTE => 0,
            SEEK_RELATIVE_ON_READ => self.progress.played,
            _ => self.progress.played + self.waiting.len() as i64,
        };
        let Some(to) = from.checked_add(offset) else {
            return false;
        };
        if to == self.progress.written {
            return true;
        }
        let Some(ahead) = to
            .checked_sub(self.progress.played)
            .and_then(|ahead| usize::try_from(ahead).ok())
            .filter(|ahead| *ahead <= self.limits.max && ahead.is_multiple_of(self.frame()))
        else {
            return false;
        };
        self.waiting.resize(ahead, 0);
        self.progress.written = to;
        true
    }

    pub fn cork(&mut self, is_corked: bool, told: &mut Vec<Told>) {
        self.is_corked = is_corked;
        if is_corked {
            self.progress.playing_for = 0;
            self.was_late = false;
        }
        self.start_when_ready(told);
    }

    /// Forgets what was not played yet, and asks for it again.
    pub fn flush(&mut self, told: &mut Vec<Told>) {
        self.waiting.clear();
        self.was_late = false;
        self.progress.written = self.progress.played;
        if let Some(seq) = self.drain.take() {
            told.push(Told::Drained(seq));
        }
        self.fill();
        self.ask(told);
    }

    /// Starts with whatever is there.
    pub fn trigger(&mut self, told: &mut Vec<Told>) {
        self.start(told);
    }

    /// Waits for enough again before going on.
    pub fn fill(&mut self) {
        if self.limits.start > 0 {
            self.is_filling = true;
            self.progress.playing_for = 0;
        }
    }

    pub fn drain(&mut self, seq: u32, told: &mut Vec<Told>) {
        if self.waiting.is_empty() {
            told.push(Told::Drained(seq));
            return;
        }
        // One drain at a time: an earlier one is over.
        if let Some(earlier) = self.drain.replace(seq) {
            told.push(Told::Drained(earlier));
        }
        self.start(told);
    }

    fn start_when_ready(&mut self, told: &mut Vec<Told>) {
        if self.is_filling && !self.is_corked && self.waiting.len() >= self.limits.start {
            self.start(told);
        }
    }

    fn start(&mut self, told: &mut Vec<Told>) {
        if self.is_filling {
            self.is_filling = false;
            self.progress.playing_for = 0;
            self.progress.dry_for = 0;
            told.push(Told::Started);
            if std::mem::take(&mut self.was_late) {
                self.allow_more(told);
            }
        }
    }

    /// On a busy computer an app is late now and then: with more waiting it is not heard.
    fn allow_more(&mut self, told: &mut Vec<Told>) {
        let frame = self.frame();
        let most = (MOST_AHEAD * frame).min(self.limits.max);
        let more = self.limits.target + MORE_AHEAD * frame;
        self.limits.target = more.min(most).max(self.limits.target);
        self.ask(told);
    }

    /// Plays its part of one block into `mix`.
    pub fn play(&mut self, mix: &mut [f32], told: &mut Vec<Told>) {
        debug_assert_eq!(mix.len(), BLOCK_FRAMES * CHANNELS);
        if !self.is_playing() {
            return;
        }
        let wanted = BLOCK_FRAMES * self.frame();
        let taken = wanted.min(self.waiting.len());
        self.gains
            .add(self.format, self.waiting.drain(..taken), mix);
        self.progress.played += taken as i64;
        if taken > 0 {
            self.progress.playing_for += taken as u64;
            self.progress.dry_for = 0;
        }
        if taken < wanted {
            self.ran_dry(taken, wanted - taken, told);
        }
        self.ask(told);
    }

    fn ran_dry(&mut self, taken: usize, missed: usize, told: &mut Vec<Told>) {
        match self.drain.take() {
            Some(seq) => told.push(Told::Drained(seq)),
            None => self.was_late = true,
        }
        if taken > 0 || self.progress.dry_for == 0 {
            told.push(Told::Underflow(self.progress.played));
        }
        self.progress.dry_for += missed as u64;
        self.progress.playing_for = 0;
        if self.limits.start > 0 {
            self.is_filling = true;
        }
    }

    fn ask(&mut self, told: &mut Vec<Told>) {
        let missing = (self.limits.target as i64 - self.waiting.len() as i64)
            .saturating_sub(self.asked)
            .min(self.limits.max as i64);
        if missing >= self.limits.request as i64 {
            self.asked += missing;
            told.push(Told::Request(missing as u32));
        }
    }
}
