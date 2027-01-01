//! What the official `agy` was recorded to say to a client of the test bed (`scripts/agy`), with a
//! made-up model behind it.

use std::path::Path;

use serde_json::Value;

#[derive(Debug, Clone)]
pub struct Line {
    /// Which program was spoken to.
    pub client: String,
    /// The client said it, not `agy`.
    pub is_ours: bool,
    pub message: Value,
}

#[derive(Debug, Clone)]
pub struct Sample(pub Vec<Line>);

impl Sample {
    pub fn read(name: &str) -> Self {
        let folder = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/agy_official");
        let path = folder.join(format!("{name}.jsonl"));
        let text = std::fs::read_to_string(&path).unwrap_or_else(|why| panic!("{path:?}: {why}"));
        let lines = text.lines().map(|line| {
            let entry: Value = serde_json::from_str(line).expect("a line");
            Line {
                client: entry["client"].as_str().unwrap_or_default().to_owned(),
                is_ours: entry["from"] == "client",
                message: entry["message"].clone(),
            }
        });
        Self(lines.collect())
    }

    /// Only what was said to and by the program `client`.
    pub fn of(&self, client: &str) -> Self {
        let lines = self.0.iter().filter(|line| line.client == client);
        Self(lines.cloned().collect())
    }

    /// Without what comes before and after the messages that say `from` and `until`.
    pub fn until(mut self, words: &str) -> Self {
        let end = self
            .0
            .iter()
            .position(|line| line.is_ours && line.message["params"]["prompt"][0]["text"] == words);
        self.0.truncate(end.expect("such a message"));
        self
    }
}
