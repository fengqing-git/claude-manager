//! What a turn came to is what it said itself, and nothing of one that was interrupted.

use cm_proto::TeamJobItem;
use pretty_assertions::assert_eq;

use super::*;

/// How often the transcript got `words` in `said`, what turns came to aside.
fn times(words: &str, said: &[Output]) -> usize {
    said.iter()
        .filter_map(|output| match output {
            Output::Items(items) => Some(items),
            _ => None,
        })
        .flatten()
        .filter(|item| matches!(item, TeamJobItem::Text { text, .. } if text == words))
        .count()
}

#[tokio::test]
async fn a_turn_without_words_after_an_interrupted_one_came_to_nothing() {
    // The first is interrupted after it spoke, or in the middle of it; the next only runs a
    // command, or not even that.
    for first in ["SERVES", "HALF"] {
        for next in ["MUTE", "MUTE RUNS"] {
            let codex = Codex::new().await;
            let mut run = codex.fresh(first).await;
            run.session().await;
            run.send(message("m1", next), true).await;
            run.delivered("m1").await;
            assert_eq!(run.turn_ended().await, None, "{first}, then {next}");
            assert_eq!(codex.asked("turn/interrupt").len(), 1, "{first}");
        }
    }
}

#[tokio::test]
async fn late_words_of_an_interrupted_turn_are_not_what_the_next_came_to() {
    let cases = [("ECHOES MUTE", None), ("ECHOES", Some("answer to ECHOES"))];
    for (next, came_to) in cases {
        let codex = Codex::new().await;
        let mut run = codex.fresh("WORK").await;
        run.tool("Bash").await;
        run.send(message("m1", next), true).await;
        run.delivered("m1").await;
        assert_eq!(run.turn_ended().await.as_deref(), came_to, "{next}");
        run.input.send(Input::Stop).await.unwrap();
        let (_, rest) = run.ended().await;
        assert_eq!(times("CM-REPORT: succeeded", &rest), 1, "{rest:?}");
    }
}
