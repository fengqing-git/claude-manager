//! What runs when a turn is interrupted, or the run is paused or stopped.

use cm_proto::TeamJobItem;
use serde_json::json;

use super::*;

const LIST: &str = "thread/backgroundTerminals/list";
const TERMINATE: &str = "thread/backgroundTerminals/terminate";

/// The calls that ended in `said`, and whether each failed.
fn results(said: &[Output]) -> Vec<(&str, bool)> {
    said.iter()
        .filter_map(|output| match output {
            Output::Items(items) => Some(items),
            _ => None,
        })
        .flatten()
        .filter_map(|item| match item {
            TeamJobItem::ToolResult { id, is_error, .. } => Some((id.as_str(), *is_error)),
            _ => None,
        })
        .collect()
}

fn is_result(output: &Output) -> bool {
    !results(std::slice::from_ref(output)).is_empty()
}

/// The processes that were asked to be ended.
fn ended(codex: &Codex) -> Vec<Value> {
    codex
        .asked(TERMINATE)
        .iter()
        .map(|asked| asked["params"]["processId"].clone())
        .collect()
}

/// Another turn: by its end the fake has taken all that was sent before, and the run has heard
/// what came of it.
async fn another_turn(run: &mut Running) {
    run.send(message("last", "and on"), false).await;
    run.delivered("last").await;
    run.turn_ended().await;
}

#[tokio::test]
async fn an_interrupt_ends_the_command_the_turn_waited_for() {
    let codex = Codex::new().await;
    let mut run = codex.fresh("RUNS").await;
    run.tool("Bash").await;
    run.send(message("m1", "hello"), true).await;
    run.delivered("m1").await;
    assert_eq!(run.turn_ended().await.as_deref(), Some("answer to hello"));
    another_turn(&mut run).await;
    let asked = codex.asked(TERMINATE);
    assert_eq!(asked.len(), 1, "{asked:?}");
    assert_eq!(
        asked[0]["params"],
        json!({"threadId": SESSION, "processId": "7101"})
    );
    run.input.send(Input::Stop).await.unwrap();
    let (end, rest) = run.ended().await;
    assert_eq!(end, End::Stopped);
    assert!(results(&rest).is_empty(), "it did not fail: {rest:?}");
}

#[tokio::test]
async fn a_server_the_model_went_on_from_is_left_running() {
    let codex = Codex::new().await;
    let mut run = codex.fresh("SERVES").await;
    run.tool("Bash").await;
    run.tool("Bash").await;
    run.send(message("m1", "RUNS"), true).await;
    run.delivered("m1").await;
    run.tool("Bash").await;
    run.send(message("m2", "hello"), true).await;
    run.delivered("m2").await;
    run.turn_ended().await;
    another_turn(&mut run).await;
    // The server is 7101: neither its own turn's interruption ends it nor the next one's.
    assert_eq!(ended(&codex), ["7102", "7103"]);
}

#[tokio::test]
async fn a_command_it_looks_at_again_is_waited_for_again() {
    let codex = Codex::new().await;
    let mut run = codex.fresh("POLLS").await;
    run.until("the other command's result", is_result).await;
    run.send(message("m1", "hello"), true).await;
    run.delivered("m1").await;
    run.turn_ended().await;
    another_turn(&mut run).await;
    assert_eq!(ended(&codex), ["7101"]);
}

#[tokio::test]
async fn a_pause_does_not_wait_for_a_server_the_model_went_on_from() {
    let codex = Codex::new().await;
    let mut run = codex.fresh("HOSTS").await;
    run.until("the other command's result", is_result).await;
    let deadline = Instant::now() + Duration::from_secs(600);
    run.input.send(Input::PauseSoon { deadline }).await.unwrap();
    assert_eq!(run.ended().await.0, End::Paused);
}

#[tokio::test]
async fn a_pause_waits_for_a_command_the_model_looks_at_again() {
    let codex = Codex::new().await;
    let mut run = codex.fresh("POLLS").await;
    for command in ["cargo test", "git status", "cargo test"] {
        run.until(command, |output| {
            matches!(output, Output::Activity { kind: CrewActivityKind::Command, text: Some(text) } if text == command)
        })
        .await;
    }
    let deadline = Instant::now() + Duration::from_millis(300);
    run.input.send(Input::PauseSoon { deadline }).await.unwrap();
    assert_eq!(run.ended().await.0, End::Paused);
    assert!(Instant::now() >= deadline, "it was cut short");
}

#[tokio::test]
async fn a_codex_that_cannot_end_commands_still_stops_talking() {
    let codex = Codex::new().await;
    std::fs::write(codex.lab.dir.path().join("noterminals"), "").unwrap();
    let mut run = codex.fresh("RUNS").await;
    run.tool("Bash").await;
    // The command goes on, and ends by itself once the next turn is over.
    run.send(message("m1", "LATER"), true).await;
    run.delivered("m1").await;
    run.until("its result", is_result).await;
    run.input.send(Input::Stop).await.unwrap();
    let (end, rest) = run.ended().await;
    assert_eq!(end, End::Stopped);
    assert_eq!(codex.asked(LIST).len(), 1);
    assert!(codex.asked(TERMINATE).is_empty());
    let over = rest
        .iter()
        .rposition(|output| matches!(output, Output::TurnEnded { .. }))
        .unwrap();
    assert!(
        !rest[over..]
            .iter()
            .any(|output| matches!(output, Output::Activity { .. })),
        "it does nothing now: {rest:?}"
    );
}

#[tokio::test]
async fn nothing_is_ended_when_no_command_runs() {
    let codex = Codex::new().await;
    let mut run = codex.fresh("RAN").await;
    run.until("its result", is_result).await;
    run.send(message("m1", "hello"), true).await;
    run.delivered("m1").await;
    run.turn_ended().await;
    another_turn(&mut run).await;
    assert_eq!(codex.asked("turn/interrupt").len(), 1);
    assert!(codex.asked(LIST).is_empty());
    assert!(codex.asked(TERMINATE).is_empty());
}

#[tokio::test]
async fn a_stop_ends_the_command_with_the_program() {
    let codex = Codex::new().await;
    let run = codex.fresh("SLEEPS").await;
    let pid: u32 = codex.lab.wrote("pid").await.parse().unwrap();
    run.input.send(Input::Stop).await.unwrap();
    assert_eq!(run.ended().await.0, End::Stopped);
    // It has a session of its own, as Codex gives each command.
    let deadline = Instant::now() + Duration::from_secs(30);
    while cm_platform::ProcessIdentity::of(pid).unwrap().is_some() {
        assert!(Instant::now() < deadline, "the command goes on");
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
}
