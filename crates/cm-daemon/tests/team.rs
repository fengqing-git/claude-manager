//! `team.agents` and what changes them, through the protocol: registering agents on this
//! computer, refusals, the event, and what a reset does to them.
#![cfg(all(feature = "fake", unix))]
#![allow(clippy::unwrap_used)]

mod common;

use cm_proto::{
    ErrorCode, Event, HostAgentKind, HostAgentTarget, NewHostAgent, RESET_CONFIRMATION,
    ResetParams, UpdateHostAgent, method,
};
use common::{TestDaemon, next_event};

fn new_agent(name: &str, kind: HostAgentKind, program: &std::path::Path) -> NewHostAgent {
    NewHostAgent {
        name: name.into(),
        kind,
        cli: None,
        program: program.display().to_string(),
        args: Vec::new(),
        model: None,
        effort: None,
        concurrency: 1,
        codex_home: None,
    }
}

#[tokio::test]
async fn agents_on_this_computer_are_registered_and_removed() {
    use std::os::unix::fs::PermissionsExt;

    let daemon = TestDaemon::start().await;
    let client = daemon.client().await;
    let events_client = daemon.client().await;
    let mut events = events_client.subscribe(None).await.unwrap();
    let dir = tempfile::tempdir().unwrap();
    let program = dir.path().join("runner");
    // A custom agent is never run to check it.
    std::fs::write(&program, "#!/bin/sh\ntouch \"$0.ran\"\n").unwrap();
    std::fs::set_permissions(&program, std::fs::Permissions::from_mode(0o755)).unwrap();
    let plain = dir.path().join("notes.txt");
    std::fs::write(&plain, "").unwrap();

    let mut with_model = new_agent("Runner", HostAgentKind::Custom, &program);
    with_model.model = Some("fast".into());
    let mut with_args = new_agent("Codex", HostAgentKind::Codex, &program);
    with_args.args = vec!["--yolo".into()];
    let mut none_at_once = new_agent("Runner", HostAgentKind::Custom, &program);
    none_at_once.concurrency = 0;
    let mut custom_effort = new_agent("Runner", HostAgentKind::Custom, &program);
    custom_effort.effort = Some("high".into());
    let mut gemini_effort = new_agent("Gemini", HostAgentKind::Gemini, &program);
    gemini_effort.effort = Some("high".into());
    for refused in [
        new_agent(
            "Runner",
            HostAgentKind::Custom,
            std::path::Path::new("runner"),
        ),
        new_agent("Runner", HostAgentKind::Custom, &plain),
        new_agent("Runner", HostAgentKind::Custom, &dir.path().join("missing")),
        new_agent(" ", HostAgentKind::Custom, &program),
        with_model,
        with_args,
        none_at_once,
        custom_effort,
        gemini_effort,
    ] {
        let error = client
            .call::<method::TeamAddAgent>(refused.clone())
            .await
            .unwrap_err();
        assert_eq!(error.code, ErrorCode::InvalidRequest, "{refused:?}");
    }

    let mut runner = new_agent("Runner", HostAgentKind::Custom, &program);
    runner.args = vec!["--fast".into(), "a b".into()];
    runner.concurrency = 2;
    let agent = client.call::<method::TeamAddAgent>(runner).await.unwrap();
    assert_eq!(agent.name, "Runner");
    assert_eq!(agent.args, ["--fast", "a b"]);
    assert_eq!(agent.concurrency, 2);
    assert_eq!((agent.version.clone(), agent.problem.clone()), (None, None));
    assert!(!dir.path().join("runner.ran").exists());
    let Event::TeamAgents(listed) =
        next_event(&mut events, |event| matches!(event, Event::TeamAgents(_))).await
    else {
        unreachable!();
    };
    assert_eq!(listed, std::slice::from_ref(&agent));
    let taken = client
        .call::<method::TeamAddAgent>(new_agent("runner", HostAgentKind::Custom, &program))
        .await
        .unwrap_err();
    assert_eq!(taken.code, ErrorCode::InvalidRequest);
    assert_eq!(
        client.call::<method::TeamAgents>(()).await.unwrap(),
        std::slice::from_ref(&agent)
    );

    let updated = client
        .call::<method::TeamUpdateAgent>(UpdateHostAgent {
            agent: agent.id.clone(),
            name: "Runner 2".into(),
            program: program.display().to_string(),
            args: Vec::new(),
            model: None,
            effort: None,
            concurrency: 40,
            codex_home: None,
        })
        .await
        .unwrap();
    assert_eq!(
        (updated.name.as_str(), updated.concurrency),
        ("Runner 2", 40),
        "no upper limit"
    );
    assert_eq!(updated.kind, HostAgentKind::Custom);
    std::fs::remove_file(&program).unwrap();
    let checked = client
        .call::<method::TeamCheckAgent>(HostAgentTarget {
            agent: agent.id.clone(),
        })
        .await
        .unwrap();
    // In the language the app shows.
    assert!(checked.problem.is_some(), "{checked:?}");

    client
        .call::<method::TeamRemoveAgent>(HostAgentTarget {
            agent: agent.id.clone(),
        })
        .await
        .unwrap();
    next_event(
        &mut events,
        |event| matches!(event, Event::TeamAgents(agents) if agents.is_empty()),
    )
    .await;
    let gone = client
        .call::<method::TeamRemoveAgent>(HostAgentTarget { agent: agent.id })
        .await
        .unwrap_err();
    assert_eq!(gone.code, ErrorCode::NotFound);

    std::fs::write(&program, "#!/bin/sh\n").unwrap();
    std::fs::set_permissions(&program, std::fs::Permissions::from_mode(0o755)).unwrap();
    client
        .call::<method::TeamAddAgent>(new_agent("Again", HostAgentKind::Custom, &program))
        .await
        .unwrap();
    client
        .call::<method::SystemReset>(ResetParams {
            confirm: RESET_CONFIRMATION.into(),
        })
        .await
        .unwrap();
    assert!(
        client
            .call::<method::TeamAgents>(())
            .await
            .unwrap()
            .is_empty()
    );
    daemon.stop().await;
}
