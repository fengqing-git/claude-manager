//! What a conversation that goes on in Claude Desktop meets in a simulated account: what Claude
//! Code has open in its Linux, and what the daemon's own small programs are told there.

use std::path::Path;
use std::sync::Arc;
use std::time::Duration;

use cm_conversations::Registered;
use cm_model::InstanceId;
use cm_proto::chat::ChatStarted;
use cm_proto::{ApiError, ClientKind, PluginActor};

use super::{daemon, simulated};
use crate::chat::Records;

/// From now on exactly `open` have registered as open in `instance`'s Linux.
pub fn open_in_linux(data: &Path, instance: InstanceId, open: Vec<Registered>) -> Option<()> {
    simulated(data, instance)?.set_open_conversations(open);
    Some(())
}

/// From now on `instance`'s Linux takes `time` to say what is open there.
pub fn slow_to_say_in_linux(data: &Path, instance: InstanceId, time: Duration) -> Option<()> {
    simulated(data, instance)?.set_slow_to_say(time);
    Some(())
}

/// What is registered as open there now.
pub fn opened_in_linux(data: &Path, instance: InstanceId) -> Option<Vec<Registered>> {
    Some(simulated(data, instance)?.open_conversations())
}

/// From now on a program of the daemon's own in `instance`'s Linux prints `answer` when its
/// command line has all of `words`.
pub fn answer_in_linux(
    data: &Path,
    instance: InstanceId,
    words: &[&str],
    answer: &str,
) -> Option<()> {
    answer_late_in_linux(data, instance, words, answer, Duration::ZERO)
}

/// The same, where it takes the program `time`.
pub fn answer_late_in_linux(
    data: &Path,
    instance: InstanceId,
    words: &[&str],
    answer: &str,
    time: Duration,
) -> Option<()> {
    let words = words.iter().map(|word| (*word).to_owned()).collect();
    simulated(data, instance)?.set_answer(words, answer.to_owned(), time);
    Some(())
}

/// Where `instance`'s Claude Code finds its conversations from now on, as its Linux says.
pub fn records_in_linux(data: &Path, instance: InstanceId, records: Records) -> Option<()> {
    simulated(data, instance)?.set_records(records);
    Some(())
}

/// `instance`'s Linux breaks while it runs.
pub fn break_linux(data: &Path, instance: InstanceId) -> Option<()> {
    simulated(data, instance)?.fail();
    Some(())
}

/// Whether the daemon counts `instance`'s Claude Desktop as running.
pub fn is_claude_desktop_running(data: &Path, instance: InstanceId) -> Option<bool> {
    Some(daemon(data)?.desktop.is_claude_running(instance))
}

/// `session` was opened for a task of the crew's, as the store keeps it.
pub async fn give_to_the_crew(data: &Path, session: &str) -> Option<()> {
    let session = session.to_owned();
    let kept = daemon(data)?
        .store
        .call(move |store| store.keep_crew_session(&session, "taaaaa"))
        .await;
    kept.ok()
}

/// A plugin opens a conversation in `folder` of `instance`, as its `chat.start` does once the
/// account lets it.
pub async fn start_for_plugin(
    data: &Path,
    instance: InstanceId,
    folder: &str,
) -> Option<Result<ChatStarted, ApiError>> {
    let plugin = PluginActor {
        id: super::PLUGIN.to_owned(),
        slug: "test-plugin".to_owned(),
        name: "Test plugin".to_owned(),
    };
    let granted = crate::chat::handlers::offered(ClientKind::Plugin);
    let viewer = crate::chat::Viewer::plugin(Arc::new(plugin), granted);
    let start = serde_json::from_value(serde_json::json!({
        "instance": instance, "folder": folder, "key": "plugin", "text": "Hello", "mode": "default",
    }))
    .ok()?;
    Some(daemon(data)?.chat.start(&viewer, start).await)
}
