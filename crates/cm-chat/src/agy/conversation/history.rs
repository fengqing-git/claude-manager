//! The conversation's past: read once as it is taken up, its newest turns into memory, and told
//! on turn by turn as they end. Where memory's items end the past goes on.

use std::collections::{BTreeSet, HashSet};

use cm_chat_proto::limits::SNAPSHOT_ITEMS;

use super::AgyConversation;
use crate::agy::past::reader::{Known, Reader};
use crate::agy::past::{AgyPast, AgyTimes, AgyTurn};
use crate::conversation::HistoryBoundary;
use crate::conversation::items::Entry;

/// Few enough that the last parts of a turn are always in memory.
const MAX_PART: usize = 500;

impl AgyConversation {
    /// `agy` told the conversation's past.
    pub(super) fn take_up(&mut self, reader: Reader) {
        let is_beside = std::mem::take(&mut self.link.is_written_beside);
        let handed = self.handed.iter().filter(|_| !self.is_refused);
        let unanswered: HashSet<String> = handed.map(|entry| entry.key.clone()).collect();
        let read = reader.finish(&Known {
            said: &self.said,
            unanswered: &unanswered,
            is_cut: self.link.is_cut,
            times: AgyTimes::default(),
        });
        if read.turns.is_empty() {
            return;
        }
        if !self.link.is_fork {
            self.forget_untold(&read.unheard);
        }
        // It has these: they are not sent again.
        let found = read.said.iter().filter(|said| {
            let mut keys = said.keys.iter();
            keys.any(|key| unanswered.contains(key))
        });
        let found: BTreeSet<String> = found.map(|said| said.id.clone()).collect();
        let keys: HashSet<&String> = read.said.iter().flat_map(|said| &said.keys).collect();
        self.handed.retain(|entry| !keys.contains(&entry.key));
        self.again.take_if(|(row, _)| found.contains(row));
        self.joined.extend(read.joined);
        if read.is_there {
            self.turn.go_on_from(read.last_step, read.last_told);
            self.link.has_run = true;
        }
        self.desktop.plan = read.plan;
        self.desktop.revision += 1;
        if self.link.has_taken_up {
            let mut turns = read.turns;
            let beside = if is_beside {
                turns.split_off(self.known_until(&turns))
            } else {
                Vec::new()
            };
            self.add_unheard_of(turns, &found);
            if !beside.is_empty() {
                // The plan before that is passed, whatever it was.
                self.pass_plan();
                self.add_beside(beside);
                self.follow_plan(read.open_plan);
            }
            return;
        }
        if self.link.is_fork {
            self.out.said.clone_from(&read.said);
            self.said = read.said;
        }
        let turns = read.turns.iter();
        self.out.past = Some(AgyPast {
            turns: turns.map(|turn| AgyTurn::of(turn.iter())).collect(),
        });
        let mut newest = 0;
        let mut count = 0;
        for turn in read.turns.iter().rev() {
            count += turn.len();
            newest += 1;
            if count >= SNAPSHOT_ITEMS {
                break;
            }
        }
        let older = read.turns.len() - newest;
        self.has_older = older > 0;
        self.add_read(read.turns.into_iter().skip(older));
        // The past has them as they are.
        self.touched.clear();
        self.follow_plan(read.open_plan);
    }

    /// The past has `turns` whole.
    pub(super) fn add_read(&mut self, turns: impl Iterator<Item = Vec<Entry>>) {
        let from = self.log.next();
        for turn in turns {
            if turn.first().is_some_and(|entry| !self.begins_turn(entry)) {
                self.parts.insert(self.log.next());
            }
            for entry in turn {
                self.add_past_entry(entry);
            }
        }
        self.read_into.push(from..self.log.next());
    }

    /// The program was another one before: what it was given and nobody heard more of stands in
    /// the past, with whatever came of it.
    fn add_unheard_of(&mut self, turns: Vec<Vec<Entry>>, found: &BTreeSet<String>) {
        for turn in turns {
            let is_found = |entry: &Entry| found.contains(&entry.item.id);
            let Some(at) = turn.iter().position(is_found) else {
                continue;
            };
            for entry in turn.into_iter().skip(at) {
                if !self.items.contains(&entry.item.id) {
                    self.touched.insert(entry.item.id.clone());
                    self.add_past_entry(entry);
                }
            }
        }
    }

    /// Whether `entry` is the message that begins a turn.
    pub(super) fn begins_turn(&self, entry: &Entry) -> bool {
        Self::is_message(&entry.item.body) && !self.joined.contains(&entry.item.id)
    }

    /// A turn that goes on for longer than memory holds is told to the past in parts: what leaves
    /// memory while it runs is there by then.
    pub(super) fn note_part(&mut self, order: u64, begins_turn: bool) {
        self.part_items += 1;
        if !begins_turn && !self.turn.begins_unasked() && self.part_items <= MAX_PART {
            return;
        }
        self.part_items = 1;
        if !begins_turn {
            let oldest = self.items.iter().next().map_or(0, |entry| entry.item.order);
            self.parts.retain(|part| *part >= oldest);
            self.parts.insert(order);
        }
        if self.turn.is_running() {
            self.turn.told_from = Some(order);
            // The part before it is whole now.
            let before = self.items.iter().rev().nth(1);
            self.touched
                .extend(before.map(|entry| entry.item.id.clone()));
        }
    }

    /// Whether the past has a turn, or a part of one, that begins with `entry`.
    fn begins_part(&self, entry: &Entry) -> bool {
        self.begins_turn(entry) || self.parts.contains(&entry.item.order)
    }

    /// From this `order` on nothing is told to the past yet: the turn runs.
    fn untold_from(&self) -> Option<u64> {
        let from = self.turn.told_from.unwrap_or_else(|| self.log.next());
        self.turn.is_running().then_some(from)
    }

    /// The turns, and parts of them, that are over and have changed, for whoever keeps the past.
    pub(super) fn tell_changed_turns(&mut self) {
        if self.touched.is_empty() && self.changed_past.is_empty() {
            return;
        }
        let touched = std::mem::take(&mut self.touched);
        let untold_from = self.untold_from();
        let order_of = |id: &String| self.items.get(id).map(|entry| entry.item.order);
        let orders = touched.iter().filter_map(order_of);
        let orders: BTreeSet<u64> = orders
            .filter(|order| untold_from.is_none_or(|from| *order < from))
            .collect();
        let entries = self.items.iter();
        let begins = entries.filter(|entry| self.begins_part(entry));
        let begins: Vec<u64> = begins.map(|entry| entry.item.order).collect();
        let of = |order: &u64| begins.iter().rposition(|from| from <= order);
        let changed: BTreeSet<usize> = orders.iter().filter_map(of).collect();
        // Of a turn whose beginning memory let go of, the past has the rest as it was.
        let oldest = begins.first().copied().unwrap_or(u64::MAX);
        let is_cut_off =
            |entry: &&Entry| entry.item.order < oldest && orders.contains(&entry.item.order);
        let alone = self.changed_past.iter();
        let alone = AgyTurn {
            is_change: true,
            ..AgyTurn::of(alone.chain(self.items.iter().filter(is_cut_off)))
        };
        for at in changed {
            let from = begins[at];
            let until = begins.get(at + 1).copied().unwrap_or(u64::MAX);
            let entries = self.items.iter();
            let turn =
                AgyTurn::of(entries.filter(|entry| (from..until).contains(&entry.item.order)));
            self.out.over.push(turn);
        }
        self.changed_past.clear();
        if !alone.items.is_empty() {
            self.out.over.push(alone);
        }
    }

    /// Where [`AgyPast`] goes on once memory's pages have run out: `Before` an item that it has
    /// too. `reference` is that item's, empty where it has none.
    pub fn history_boundary(&self) -> HistoryBoundary {
        if !self.has_older && !self.items.has_dropped() {
            return HistoryBoundary::None;
        }
        let untold_from = self.untold_from();
        let mut entries = self.items.iter().filter(|entry| !entry.is_own);
        // By what each turn, or part of one, is told there.
        let is_there = |entry: &&Entry| {
            let order = entry.item.order;
            let was_read = self.read_into.iter().any(|it| it.contains(&order));
            was_read || (self.begins_part(entry) && untold_from.is_none_or(|from| order < from))
        };
        match entries.find(is_there) {
            Some(oldest) => HistoryBoundary::Before {
                item: oldest.item.id.clone(),
                reference: oldest.reference.clone().unwrap_or_default(),
            },
            None => HistoryBoundary::Latest,
        }
    }

    /// The oldest `order` memory's pages give.
    pub(super) fn memory_floor(&self) -> u64 {
        match self.history_boundary() {
            HistoryBoundary::Before { item, .. } => {
                self.items.get(&item).map_or(0, |entry| entry.item.order)
            }
            HistoryBoundary::None => 0,
            HistoryBoundary::Latest => self.untold_from().unwrap_or(0),
        }
    }
}
