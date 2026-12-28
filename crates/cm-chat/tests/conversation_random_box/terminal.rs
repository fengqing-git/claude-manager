//! The terminal: its box, what may cover it, and whoever sits there.

use super::{Day, Happening, holds};

pub(super) const DRAFT: &str = "a draft of mine";
const OLDER: &str = "an older prompt of mine";
const ESC: &str = "\u{1b}";
const PASTE: &str = "\u{1b}[200~";
const PASTE_END: &str = "\u{1b}[201~";
/// Nobody can keep apart what is written into the box while a message goes in.
const QUIET_MS: i64 = 6_000;

/// What takes the keys while the plugin still reads and fills the box.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Cover {
    /// Enter does nothing.
    Transcript,
    /// Enter puts an older prompt into the box.
    Search,
}

impl Day {
    pub(super) fn types(&mut self, keys: String) {
        self.busy_at = self.harness.now;
        self.writes(&format!("  types {keys:?}"));
        if keys == "\r" {
            self.early.push_back(!self.is_turn_heard);
        }
        let at = self.harness.now + self.dice.between(2, 40);
        self.typed_at = self.awake(at).max(self.typed_at + 1);
        self.add(self.typed_at, Happening::Typed(keys));
    }

    pub(super) fn typed(&mut self, keys: &str) {
        if keys == "\r" {
            self.enter();
        } else if keys == ESC {
            if self.cover.take().is_some() {
                self.writes("Esc closes what is over the box");
            } else if self.turn.is_some() {
                self.wrongs.push("an Esc stopped a turn".to_owned());
                self.stop("an Esc");
            }
        } else if let Some(pasted) = keys.strip_prefix(PASTE)
            && self.cover.is_none()
        {
            let shows = self.harness.now + self.dice.between(40, 100);
            self.unseen = Some((shows, self.in_box.clone()));
            self.in_box
                .push_str(pasted.strip_suffix(PASTE_END).unwrap_or(pasted));
        }
    }

    fn enter(&mut self) {
        let is_early = self.early.pop_front().expect("pressed");
        if self.cover == Some(Cover::Search) {
            self.finds_an_older_one();
        } else if self.cover.is_some() || holds(&self.lossy, self.harness.now).is_some() {
            self.writes("Enter does nothing");
        } else {
            self.unseen = None;
            let words = std::mem::take(&mut self.in_box).trim().to_owned();
            if !words.is_empty() {
                self.is_behind_early |= is_early;
                self.submit(words);
            }
        }
    }

    /// Somebody sees it there after a while, and takes it out.
    fn finds_an_older_one(&mut self) {
        self.cover = None;
        self.unseen = None;
        self.writes(&format!(
            "Enter puts an older prompt over {:?}",
            self.in_box
        ));
        OLDER.clone_into(&mut self.in_box);
        let after = self.dice.between(1_000, 60_000);
        self.add(self.harness.now + after, Happening::Draft(OLDER));
    }

    pub(super) fn covered(&mut self, cover: Option<Cover>) {
        self.cover = cover;
        self.writes(&format!("over the box: {cover:?}"));
    }

    /// Only into an empty box that nothing is about to go into.
    pub(super) fn draft(&mut self, words: &'static str) {
        if self.in_box.contains(words) {
            // With whatever went in behind it.
            self.in_box.clear();
            self.writes("the draft goes");
            return;
        }
        let is_quiet = self.in_box.trim().is_empty()
            && self.unseen.is_none()
            && self.cover.is_none()
            && self.is_box_idle()
            && self.harness.now - self.busy_at > QUIET_MS;
        let after = self.dice.between(1_000, 40_000);
        if is_quiet {
            self.writes("somebody writes a draft");
            words.clone_into(&mut self.in_box);
            self.add(self.harness.now + after, Happening::Draft(words));
        }
    }

    pub(super) fn has_draft(&self) -> bool {
        self.in_box.contains(DRAFT) || self.in_box.contains(OLDER)
    }

    /// As the plugin reads it.
    pub(super) fn shown(&self) -> &str {
        match &self.unseen {
            Some((from, before)) if self.harness.now < *from => before,
            _ => &self.in_box,
        }
    }
}
