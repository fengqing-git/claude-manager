//! The desktop's own controls through the runner: Ultracode, fast mode, the output style and
//! stopping a task go to the engine, which asks the bridge once per key and shows the CLI's
//! answer in `chat.desktop`, and so does closing a menu; a refresh goes to the bridge straight.

use cm_daemon::testing::{ChatProbe, ProbeEvent, ProbeLaunch};
use cm_proto::chat::ChatCommandResult;
use cm_proto::chat::desktop::{ChatDesktop, DesktopAction, DesktopRefresh, DesktopTaskState};
use serde_json::{Value, json};

use crate::support::{Run, SESSION, Viewer, WAIT, commands_until, event, file_until, hello, open};

/// The bridge's last command of `kind`, once there is one.
async fn sent(bridge: &std::path::Path, kind: &str) -> Value {
    let commands = commands_until(bridge, |command| command["type"] == kind).await;
    commands
        .into_iter()
        .rfind(|command| command["type"] == kind)
        .unwrap()
}

/// Waits until `chat.desktop` shows what `enough` takes, taking the events meanwhile.
async fn desktop_until(
    probe: &mut ChatProbe,
    viewer: &mut Viewer,
    enough: impl Fn(&ChatDesktop) -> bool,
) -> ChatDesktop {
    let deadline = tokio::time::Instant::now() + WAIT;
    loop {
        let desktop = probe.desktop().await.unwrap();
        if enough(&desktop) {
            return desktop;
        }
        assert!(
            tokio::time::Instant::now() < deadline,
            "the desktop never showed it: {desktop:#?}"
        );
        let left = viewer.others.len();
        viewer
            .within(probe, WAIT, |viewer| viewer.others.len() > left)
            .await;
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn the_four_switches_reach_the_bridge_and_show_in_the_desktop() {
    let run = Run::start().await;
    let host = run.host().await;
    let mut probe = run
        .chat(&host.id, ProbeLaunch::Resume(SESSION.into()))
        .await;
    let mut viewer = open(&mut probe).await;
    let bridge = run.bridge(&host.id);
    file_until(&run.ctl_file("claude-1.args"), |bytes| !bytes.is_empty()).await;
    let ultracode = DesktopAction::SetUltracode { is_on: true };
    assert!(
        probe
            .desktop_command("u0", ultracode.clone())
            .await
            .is_err(),
        "nothing to switch before hello"
    );
    run.say(&host.id, &[hello(SESSION)]);
    commands_until(&bridge, |command| command["type"] == "read_modes").await;
    run.say(
        &host.id,
        &[
            event(json!({"kind": "tool_start", "id": "b", "tool": "Bash",
                "input": {"command": "npm run build", "run_in_background": true}, "agent": null})),
            event(
                json!({"kind": "tool_end", "id": "b", "isError": false, "text": "",
                "agent": null, "task": {"id": "bash_7", "name": "build"}, "worktree": null}),
            ),
        ],
    );
    let shown = desktop_until(&mut probe, &mut viewer, |desktop| !desktop.tasks.is_empty()).await;
    let task = shown.tasks[0].id.clone();
    assert_eq!(shown.chat, probe.status().chat);

    // Ultracode: the bridge is asked once, whatever the key's repeats.
    assert_eq!(
        probe.desktop_command("u1", ultracode.clone()).await,
        Ok(ChatCommandResult::Done)
    );
    assert_eq!(sent(&bridge, "set_ultracode").await["isOn"], true);
    let switching = probe.desktop().await.unwrap().ultracode;
    assert!(switching.is_switching && !switching.is_on);
    assert_eq!(
        probe.desktop_command("u1", ultracode).await,
        Ok(ChatCommandResult::Done)
    );
    run.say(
        &host.id,
        &[event(
            json!({"kind": "ultracode", "isOn": true, "text": "Ultracode on (this session only)"}),
        )],
    );
    desktop_until(&mut probe, &mut viewer, |desktop| desktop.ultracode.is_on).await;

    // Fast mode, by the plugin's answer to its request.
    assert_eq!(
        probe
            .desktop_command("f1", DesktopAction::SetFast { is_on: true })
            .await,
        Ok(ChatCommandResult::Done)
    );
    let request = sent(&bridge, "set_fast").await["requestId"].clone();
    run.say(
        &host.id,
        &[event(
            json!({"kind": "fast", "requestId": request, "isOn": null,
            "text": "Fast mode ON", "setting": null}),
        )],
    );
    desktop_until(&mut probe, &mut viewer, |desktop| {
        desktop.modes.is_fast == Some(true) && !desktop.modes.is_switching_fast
    })
    .await;

    // The output style.
    let style = DesktopAction::SetOutputStyle {
        name: "Concise".into(),
    };
    assert_eq!(
        probe.desktop_command("s1", style).await,
        Ok(ChatCommandResult::Done)
    );
    let asked = sent(&bridge, "set_output_style").await;
    assert_eq!(asked["name"], "Concise");
    run.say(
        &host.id,
        &[event(
            json!({"kind": "output_style", "requestId": asked["requestId"],
            "name": "Concise", "current": "concise", "text": ""}),
        )],
    );
    desktop_until(&mut probe, &mut viewer, |desktop| {
        desktop.modes.output_style.as_deref() == Some("concise")
    })
    .await;

    // Stopping the background task, by its id in the panel.
    let stop = DesktopAction::StopTask { task: task.clone() };
    assert_eq!(
        probe.desktop_command("x1", stop).await,
        Ok(ChatCommandResult::Done)
    );
    let asked = sent(&bridge, "stop_task").await;
    assert_eq!(asked["task"], "bash_7");
    run.say(
        &host.id,
        &[event(
            json!({"kind": "task_stop", "requestId": asked["requestId"],
            "task": "bash_7", "ok": true, "text": ""}),
        )],
    );
    desktop_until(&mut probe, &mut viewer, |desktop| {
        desktop.tasks[0].state == DesktopTaskState::Stopped
    })
    .await;
    let unknown = DesktopAction::StopTask {
        task: "nothing".into(),
    };
    assert!(probe.desktop_command("x2", unknown).await.is_err());

    // The service's own controls still go to the bridge as they are.
    let refresh = DesktopAction::Refresh {
        what: DesktopRefresh::Context,
    };
    assert_eq!(
        probe.desktop_command("r1", refresh).await,
        Ok(ChatCommandResult::Done)
    );
    sent(&bridge, "context").await;
    let commands = commands_until(&bridge, |command| command["type"] == "context").await;
    let switches = |kind: &str| {
        commands
            .iter()
            .filter(|command| command["type"] == kind)
            .count()
    };
    assert_eq!(
        ["set_ultracode", "set_fast", "set_output_style", "stop_task"].map(switches),
        [1, 1, 1, 1],
        "each once"
    );
    assert!(
        viewer
            .others
            .iter()
            .any(|event| matches!(event, ProbeEvent::DesktopChanged))
    );
    // Closing a menu is the engine's, which knows of none here.
    assert_eq!(
        probe.desktop_command("m1", DesktopAction::CloseMenu).await,
        Err("no menu holds the terminal".to_owned())
    );
    run.stop().await;
}
