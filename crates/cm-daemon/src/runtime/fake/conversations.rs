//! What Claude Code has open in a simulated account, and what its Linux answers the daemon's own
//! small programs: nothing, unless a test says (`crate::testing`).

use std::time::Duration;

use cm_conversations::Registered;
use cm_instance::StoppedConversation;

use super::{FakeAccount, lock};
use crate::chat::Records;

#[derive(Default)]
pub(super) struct Told {
    open: Vec<Registered>,
    /// How long it takes to say what is open.
    takes: Duration,
    /// The words of a command line that gets the answer beside them, after so long; the newest
    /// that fits.
    answers: Vec<(Vec<String>, String, Duration)>,
    records: Records,
}

impl FakeAccount {
    /// From now on exactly `open` have registered.
    pub(crate) fn set_open_conversations(&self, open: Vec<Registered>) {
        lock(&self.runtime.conversations)
            .entry(self.id)
            .or_default()
            .open = open;
    }

    pub(crate) fn open_conversations(&self) -> Vec<Registered> {
        lock(&self.runtime.conversations)
            .get(&self.id)
            .map_or_else(Vec::new, |told| told.open.clone())
    }

    /// From now on it takes `time` to say what is open.
    pub(crate) fn set_slow_to_say(&self, time: Duration) {
        lock(&self.runtime.conversations)
            .entry(self.id)
            .or_default()
            .takes = time;
    }

    /// What the daemon is told is open, once Linux got to it.
    pub(crate) async fn say_open_conversations(&self) -> Vec<Registered> {
        let takes = lock(&self.runtime.conversations)
            .get(&self.id)
            .map_or(Duration::ZERO, |told| told.takes);
        if !takes.is_zero() {
            tokio::time::sleep(takes).await;
        }
        self.open_conversations()
    }

    pub(crate) fn end_conversation(
        &self,
        session: &str,
        spares_desktop: bool,
    ) -> StoppedConversation {
        let mut conversations = lock(&self.runtime.conversations);
        let told = conversations.entry(self.id).or_default();
        let before = told.open.len();
        told.open
            .retain(|open| open.session != session || (spares_desktop && open.desktop));
        StoppedConversation {
            stopped: u32::try_from(before - told.open.len()).unwrap_or(u32::MAX),
            left: 0,
        }
    }

    /// Where its Claude Code finds its conversations from now on.
    pub(crate) fn set_records(&self, records: Records) {
        lock(&self.runtime.conversations)
            .entry(self.id)
            .or_default()
            .records = records;
    }

    pub(crate) fn records(&self) -> Records {
        lock(&self.runtime.conversations)
            .get(&self.id)
            .map_or_else(Records::default, |told| told.records)
    }

    /// From now on a program whose command line has all of `words` prints `answer`, which takes
    /// it `time`.
    pub(crate) fn set_answer(&self, words: Vec<String>, answer: String, time: Duration) {
        lock(&self.runtime.conversations)
            .entry(self.id)
            .or_default()
            .answers
            .push((words, answer, time));
    }

    pub(crate) async fn answer(&self, argv: &[String]) -> Result<Vec<u8>, String> {
        let (answer, time) = self
            .answer_to(argv)
            .ok_or_else(|| "a simulated account runs no programs".to_owned())?;
        if !time.is_zero() {
            tokio::time::sleep(time).await;
        }
        Ok(answer.into_bytes())
    }

    fn answer_to(&self, argv: &[String]) -> Option<(String, Duration)> {
        let conversations = lock(&self.runtime.conversations);
        let mut answers = conversations.get(&self.id)?.answers.iter().rev();
        answers
            .find(|(words, ..)| words.iter().all(|word| argv.contains(word)))
            .map(|(_, answer, time)| (answer.clone(), *time))
    }
}
