//! The sandbox a thread has, said by Codex, and what a member is told about it.

use super::*;

/// The texts the first turn was given.
fn first_input(codex: &Codex) -> Vec<String> {
    codex.asked("turn/start")[0]["params"]["input"]
        .as_array()
        .unwrap()
        .iter()
        .filter_map(|item| item["text"].as_str().map(str::to_owned))
        .collect()
}

fn is_restriction(output: &Output) -> bool {
    matches!(output, Output::Restricted(_))
}

#[tokio::test]
async fn a_restricted_sandbox_is_said_and_the_member_told_not_to_commit() {
    let codex = Codex::new().await;
    std::fs::write(codex.lab.dir.path().join("restricted"), "").unwrap();
    let mut run = codex.fresh("Do it").await;
    let said = run.until("its sandbox", is_restriction).await;
    assert!(matches!(said, Output::Restricted(true)), "{said:?}");
    run.turn_ended().await;
    let input = first_input(&codex);
    assert_eq!(input.len(), 2);
    assert!(input[1].contains("Do not try to commit"), "{input:?}");
    run.send(message("m1", "more"), false).await;
    run.turn_ended().await;
    let second = codex.asked("turn/start")[1]["params"]["input"].to_string();
    assert!(!second.contains("Do not try to commit"), "told once");
}

#[tokio::test]
async fn full_access_given_later_is_said() {
    let codex = Codex::new().await;
    std::fs::write(codex.lab.dir.path().join("restricted"), "").unwrap();
    let mut run = codex.fresh("FREED").await;
    run.until("its sandbox", |output| {
        matches!(output, Output::Restricted(true))
    })
    .await;
    run.until("full access", |output| {
        matches!(output, Output::Restricted(false))
    })
    .await;
    run.until("no sandbox", |output| {
        matches!(output, Output::Sandboxed(false))
    })
    .await;
}

#[tokio::test]
async fn whether_commands_run_in_a_sandbox_is_said_only_as_codex_says_it() {
    for (file, said) in [
        (None, vec![false]),
        (Some("restricted"), vec![true]),
        (Some("external"), vec![true]),
        (Some("nosandbox"), vec![]),
    ] {
        let codex = Codex::new().await;
        if let Some(file) = file {
            std::fs::write(codex.lab.dir.path().join(file), "").unwrap();
        }
        let mut run = codex.fresh("Do it").await;
        run.turn_ended().await;
        run.input.send(Input::Stop).await.unwrap();
        let (_, rest) = run.ended().await;
        let sandboxed: Vec<bool> = rest
            .iter()
            .filter_map(|output| match output {
                Output::Sandboxed(is_sandboxed) => Some(*is_sandboxed),
                _ => None,
            })
            .collect();
        assert_eq!(sandboxed, said, "{file:?}");
    }
}

#[tokio::test]
async fn a_codex_that_refuses_the_policy_gets_its_turn_without_one() {
    let codex = Codex::new().await;
    std::fs::write(codex.lab.dir.path().join("nopolicy"), "").unwrap();
    let mut run = codex.fresh("Do it").await;
    assert_eq!(run.turn_ended().await.as_deref(), Some("answer to Do it"));
    let turns = codex.asked("turn/start");
    assert_eq!(turns.len(), 2);
    assert!(turns[1]["params"].get("sandboxPolicy").is_none());
    assert!(turns[1]["params"].get("approvalPolicy").is_none());
}
