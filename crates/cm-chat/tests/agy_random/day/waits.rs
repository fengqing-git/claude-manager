//! What must hold of the messages that wait: who goes before whom, who waits for whom, and that
//! nobody waits for nothing.

use cm_chat::conversation::PersonMessages;
use cm_chat_proto::{ChatItem, ItemBody, QueuedMessage};

use super::{Day, Once};

/// What waited as the person stopped what ran, and how much `agy` was asked and all was told by
/// then.
#[derive(Debug, Default)]
pub(super) struct Stopped {
    words: Vec<String>,
    asked: usize,
    lines: usize,
}

impl Day {
    /// Whatever the person says is for the model while that works.
    pub(super) fn is_always_urgent(&self) -> bool {
        self.talk.config.person != PersonMessages::AfterTurn
    }

    /// The app itself said it, to the engine there is: another one takes it for the person's.
    pub(super) fn is_apps_own(&self, words: &str) -> bool {
        let mut order = self.order.iter();
        order.any(|one| !one.is_persons && one.words == words && one.engine == self.engines)
    }

    /// What was to go in a mode that was refused goes only once the person says so.
    pub(super) fn nothing_goes_unagreed(&self) {
        let is_persons = |words: &&String| {
            let mut order = self.order.iter();
            order.any(|one| one.is_persons && one.words == **words)
        };
        let sent = self.agy.sent_unagreed().iter();
        let gone: Vec<&String> = sent.filter(is_persons).collect();
        assert!(gone.is_empty(), "nobody agreed to that: {gone:?}");
    }

    /// The person chose the mode, or an engine began in it.
    pub(super) fn mode_is_chosen(&mut self, is_plan: bool) {
        self.stopped = Stopped::default();
        self.is_to_plan = is_plan;
        self.has_word = false;
        self.never_planned = self.agy.never_planned();
    }

    /// The person said something, or had what waits sent.
    pub(super) fn person_agrees(&mut self) {
        self.stopped = Stopped::default();
        self.agy.is_agreed();
        // Before they were told of it what they say is no word on that.
        self.has_word |=
            self.talk.engine.has_plan_given_way() && self.times_told() > self.told_before;
        self.refused_since = (self.agy.refused_modes(), self.agy.refused_for_sure());
    }

    /// How often the conversation says that nothing guards a plan.
    pub(super) fn times_told(&self) -> usize {
        let is_that = |item: &&ChatItem| {
            let ItemBody::Notice { code, .. } = &item.body else {
                return false;
            };
            code == "agy_plugin_off"
        };
        self.talk
            .viewer
            .ordered()
            .into_iter()
            .filter(is_that)
            .count()
    }

    /// The person said `words`, which counts for as long as they do not take that back: a stop
    /// before it is the last they said then.
    pub(super) fn person_says(&mut self, words: &str) {
        self.has_stopped = false;
        if let Some(said) = &mut self.said_since_stop {
            said.push(words.to_owned());
        }
    }

    pub(super) fn person_stops(&mut self) {
        self.has_stopped = true;
        self.said_since_stop = Some(Vec::new());
        self.note_stopped();
    }

    /// What the app itself has waiting as the person stops what runs, and says nothing since.
    fn note_stopped(&mut self) {
        let is_held = self.talk.config.person == PersonMessages::AtOnce && self.is_busy();
        let is_apps = |entry: &&QueuedMessage| self.is_apps_own(&entry.text);
        let queue = self.talk.viewer.queue.iter();
        let is_for_message = queue
            .clone()
            .any(|entry| !is_apps(&entry) && !entry.is_failed);
        let stopped = queue
            .filter(|entry| !is_for_message && (is_held || entry.is_failed))
            .filter(is_apps)
            .map(|entry| entry.text.clone())
            .collect();
        self.stopped = Stopped {
            words: stopped,
            asked: self.agy.asked().len(),
            lines: self.talk.log.len(),
        };
    }

    /// None of that goes before anybody says a word, or the model does something by itself.
    pub(super) fn what_was_stopped_waits(&mut self) {
        let Stopped {
            words,
            asked,
            lines,
        } = &self.stopped;
        if words.is_empty() {
            return;
        }
        let since = self.agy.asked().into_iter().skip(*asked);
        let mut went = since.flat_map(|text| text.split("\n\n"));
        let gone = went.find(|part| words.iter().any(|words| words == part));
        assert_eq!(gone, None, "it goes though the person stopped");
        let is_word = |line: &String| {
            ["agent_message_chunk", "tool_call ", "elicitation"]
                .iter()
                .any(|word| line.contains(&format!("agy: {word}")))
        };
        if self.talk.log.iter().skip(*lines).any(is_word) {
            self.stopped = Stopped::default();
        }
    }

    pub(super) fn is_taken_back(&mut self, words: &str) {
        let Some(said) = &mut self.said_since_stop else {
            return;
        };
        if let Some(at) = said.iter().position(|said| said == words) {
            said.remove(at);
            self.has_stopped |= said.is_empty();
        }
    }

    /// Whether what the app itself says may go in another mode than the one for plans: the person
    /// chose that, or spoke since nothing guards a plan, or `agy` would not plan.
    fn may_go_unplanned(&mut self) -> bool {
        // `agy` may not take the mode that they said it goes in, and what they said was turned
        // down for the plan as well: that takes another word.
        let refused = (self.agy.refused_modes(), self.agy.refused_for_sure());
        self.has_word &= self.talk.engine.has_plan_given_way() && refused == self.refused_since;
        !self.is_to_plan || self.has_word || self.agy.never_planned() > self.never_planned
    }

    /// What was to be planned goes in no other mode before the person says so. What they said
    /// themselves waits for their word whatever they chose.
    pub(super) fn nothing_goes_unplanned(&mut self) {
        let may_go = self.may_go_unplanned();
        if !self.talk.engine.has_plan_given_way() {
            self.told_before = self.times_told();
        }
        // It may have been on its way as that changed.
        let could_go = std::mem::replace(&mut self.could_go, may_go);
        let mut gone = self.agy.take_sent_unplanned();
        gone.retain(|words| {
            let is_persons = self
                .order
                .iter()
                .any(|one| one.is_persons && one.words == *words);
            is_persons || (self.is_apps_own(words) && !may_go && !could_go)
        });
        assert!(gone.is_empty(), "it was to be planned: {gone:?}");
    }

    /// Nothing runs and nothing is under way: what waits then waits for the person, and the app's
    /// own do not, unless the person stopped something.
    pub(super) fn nobody_is_stuck(&mut self) {
        if !self.is_alive || self.is_looking || self.talk.engine.is_ended() {
            return;
        }
        self.agy.serve(&mut self.talk);
        self.nothing_goes_unplanned();
        let is_at_rest = self.talk.engine.is_open()
            && self.agy.is_at_rest()
            && !self.is_busy()
            && self.talk.waiting_cards().is_empty()
            && self.agy.helpers() + self.agy.behind() == 0;
        if !is_at_rest {
            return;
        }
        assert!(
            !self.talk.engine.has_next(),
            "it would go, and nobody sends it"
        );
        let queue = &self.talk.viewer.queue;
        let is_kept = queue.iter().any(|entry| entry.is_failed);
        let is_excused = self.has_stopped || self.is_theirs_to_say();
        if is_excused || !is_kept || self.talk.engine.usage_limit().is_some() {
            return;
        }
        let own = self.apps_own_waiting();
        // What nobody could tell of is tried again in a while.
        let is_tried_again = self.talk.next_timer().is_some();
        assert!(
            own.is_empty() || is_tried_again,
            "the app's own wait for the person: {own:?}"
        );
    }

    /// Nothing guards a plan, and they did not say yet how it goes on: the app's own wait for that.
    fn is_theirs_to_say(&self) -> bool {
        self.talk.engine.has_plan_given_way() && !self.has_word
    }

    fn apps_own_waiting(&self) -> Vec<&str> {
        let queue = self.talk.viewer.queue.iter();
        let words = queue.map(|entry| entry.text.as_str());
        words.filter(|words| self.is_apps_own(words)).collect()
    }

    /// Somebody can tell again, and nobody says a word: the app's own go within a minute.
    pub(super) fn the_apps_own_go_by_themselves(&mut self) {
        self.nothing_goes_unplanned();
        let is_excused = self.has_stopped || self.is_theirs_to_say();
        if is_excused || self.talk.engine.usage_limit().is_some() {
            return;
        }
        self.talk.advance(61_000);
        self.settles();
        let own = self.apps_own_waiting();
        let has_given_way = self.talk.engine.has_plan_given_way();
        assert!(
            own.is_empty(),
            "nobody is there, and it waits: {own:?} given way {has_given_way} heard {} of {:?}",
            self.has_word,
            self.talk.viewer.queue
        );
    }

    /// Of what the person said to one engine, the first goes first, whatever became of it
    /// meanwhile. A command waits for a turn of its own.
    pub(super) fn first_said_goes_first(&self) {
        let asked = self.agy.asked();
        let place = |words: &str| {
            let mut asked = asked.iter().enumerate();
            asked.find_map(|(at, text)| {
                let part = text.split("\n\n").position(|part| part == words)?;
                Some((at, part))
            })
        };
        let own = self.order.iter();
        let own: Vec<&Once> = own
            .filter(|one| one.is_persons && !one.words.contains('/'))
            .collect();
        for (at, one) in own.iter().enumerate() {
            let Some(first) = place(&one.words) else {
                continue;
            };
            for other in &own[at + 1..] {
                let is_alike = one.engine == other.engine && one.is_urgent == other.is_urgent;
                let is_before = place(&other.words).is_some_and(|then| then < first);
                let (words, later) = (&one.words, &other.words);
                assert!(!is_alike || !is_before, "{words} was said before {later}");
            }
        }
    }

    /// What a turn did not take was the first in line: nothing goes before it from then on.
    pub(super) fn nothing_overtakes(&self) {
        let asked = self.agy.asked();
        let heard = |words: &str, from: usize| {
            let mut behind = asked.iter().enumerate().skip(from);
            behind.find_map(|(at, text)| {
                let part = text.split("\n\n").position(|part| part == words)?;
                Some((at, part))
            })
        };
        let is_always = self.is_always_urgent();
        // Another engine knows of none that it was urgent, unless all of the person's are. What the
        // app itself said is as good as said anew once it waited for the person.
        let is_behind = |one: &Once, other: &Once| match (one.is_persons, other.is_persons) {
            (true, true) => is_always || !other.is_urgent || one.engine == other.engine,
            (false, false) => one.engine == other.engine && !self.kept.contains(&one.words),
            _ => false,
        };
        let turned_down = self.agy.turned_down().iter();
        for (text, from) in turned_down.zip(self.agy.turned_down_at()) {
            let known = |part| self.order.iter().find(|one| one.words == part);
            let own: Vec<&Once> = text.split("\n\n").filter_map(known).collect();
            let places = own.iter().filter_map(|one| heard(&one.words, *from));
            assert!(places.is_sorted(), "in another order: {text}");
            for one in &own {
                let Some(place) = heard(&one.words, *from) else {
                    continue;
                };
                for other in self.order.iter().filter(|other| is_behind(one, other)) {
                    let then = heard(&other.words, 0);
                    let is_own = own.iter().any(|own| own.words == other.words);
                    let overtook = then.is_some_and(|then| then.0 >= *from && then < place);
                    assert!(is_own || !overtook, "{} before {text}", other.words);
                }
            }
        }
    }
}
