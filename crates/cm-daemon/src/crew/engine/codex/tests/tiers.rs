//! The service tier a Codex is asked for, and one that is refused.

use super::*;

/// The tiers asked for, by method, as a start or a turn gave them.
fn tiers(codex: &Codex, method: &str) -> Vec<Option<String>> {
    codex
        .asked(method)
        .iter()
        .map(|asked| asked["params"].get("serviceTier"))
        .map(|tier| tier.map(|tier| tier.as_str().unwrap().to_owned()))
        .collect()
}

#[tokio::test]
async fn a_speed_goes_with_every_start_resume_and_turn_and_none_is_left_out() {
    for tier in [
        None,
        Some("priority"),
        Some("ultrafast"),
        Some("default"),
        Some("--yolo x"),
    ] {
        let codex = Codex::new().await;
        let expected = tier.filter(|tier| *tier != "--yolo x").map(str::to_owned);
        for start in [fresh("Do it"), resume(None)] {
            let mut spec = codex.spec(start);
            spec.tier = tier.map(str::to_owned);
            let mut run = codex.start(spec).await;
            run.turn_ended().await;
        }
        for (method, count) in [("thread/start", 1), ("thread/resume", 1), ("turn/start", 2)] {
            assert_eq!(
                tiers(&codex, method),
                vec![expected.clone(); count],
                "{method} {tier:?}"
            );
        }
        // By `codex exec`.
        std::fs::write(codex.lab.dir.path().join("old"), "").unwrap();
        for start in [fresh("Do it"), resume(None)] {
            let mut spec = codex.spec(start);
            spec.tier = tier.map(str::to_owned);
            let mut run = codex.start(spec).await;
            run.turn_ended().await;
        }
        let execs = codex.lab.read("execs");
        assert_eq!(execs.lines().count(), 2);
        for line in execs.lines() {
            match &expected {
                Some(tier) => {
                    let setting = format!("service_tier=\\\"{tier}\\\"");
                    assert!(line.contains(&setting), "{line}");
                }
                None => assert!(!line.contains("service_tier"), "{line}"),
            }
        }
    }
}

fn says_without_tier(output: &Output) -> bool {
    matches!(output, Output::Items(items) if items.iter().any(|item| matches!(
        item,
        cm_proto::TeamJobItem::Notice { text, is_error: false } if text.contains("`ultrafast`")
    )))
}

#[tokio::test]
async fn a_speed_that_is_refused_is_said_and_the_work_goes_on_without_it() {
    for (refuses, is_exec, expected) in [
        ("notier", false, "answer to Go on with the message above."),
        ("notier-thread", false, "answer to Do it"),
        ("notier", true, "exec answer"),
    ] {
        let codex = Codex::new().await;
        std::fs::write(codex.lab.dir.path().join(refuses), "").unwrap();
        if is_exec {
            std::fs::write(codex.lab.dir.path().join("old"), "").unwrap();
        }
        let mut spec = codex.spec(fresh("Do it"));
        spec.tier = Some("ultrafast".into());
        let mut run = codex.start(spec).await;
        run.until("what it goes on without", says_without_tier)
            .await;
        assert_eq!(
            run.turn_ended().await.as_deref(),
            Some(expected),
            "{refuses}"
        );
        run.send(message("m1", "more"), false).await;
        run.delivered("m1").await;
        run.turn_ended().await;
        run.input.send(Input::Stop).await.unwrap();
        let (end, rest) = run.ended().await;
        assert_eq!(end, End::Stopped);
        assert!(!rest.iter().any(says_without_tier), "once");
        if is_exec {
            let execs = codex.lab.read("execs");
            assert!(execs.lines().next().unwrap().contains("service_tier"));
            assert!(
                execs
                    .lines()
                    .skip(1)
                    .all(|line| !line.contains("service_tier"))
            );
        }
    }
}
