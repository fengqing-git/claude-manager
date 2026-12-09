#![allow(clippy::unwrap_used)]

use cm_proto::MAX_CREW_MACHINES;
use pretty_assertions::assert_eq;
use serde_json::json;

use super::report;

#[test]
fn reads_what_the_command_says_within_bounds() {
    let machines = report::parse(
        "\n{\"machines\":[{\"name\":\"ci\\u0007\",\"slots\":2,\"running\":[{\"label\":\"build\",\
         \"task\":\"t1\",\"since\":\"2026-01-01T00:00:00Z\"},{\"since\":\"soon\"}]}]}\n",
    )
    .unwrap();
    assert_eq!(machines.len(), 1);
    assert_eq!(
        (machines[0].name.as_str(), machines[0].slots),
        ("ci", Some(2))
    );
    let running = &machines[0].running;
    assert_eq!(running[0].task.as_deref(), Some("t1"));
    assert!(running[0].since.is_some());
    assert_eq!((running[1].label.as_str(), running[1].since), ("", None));

    let many: Vec<_> = (0..40)
        .map(|number| json!({"name": number.to_string()}))
        .collect();
    let machines = report::parse(&json!({"machines": many}).to_string()).unwrap();
    assert_eq!(machines.len(), MAX_CREW_MACHINES);

    for wrong in ["", "{}", "[]", "machines: none", "{\"machines\":[{}]}"] {
        let problem = report::parse(wrong).unwrap_err();
        assert!(problem.contains("not JSON like"), "{wrong}: {problem}");
    }
}

#[cfg(unix)]
mod crew {
    use cm_proto::UpdateCrewProject;
    use pretty_assertions::assert_eq;
    use serde_json::json;

    use crate::crew::tests::{Fixture, fixture};
    use crate::mcp::HostJobs;

    async fn with_command(fixture: &Fixture, command: &str) {
        fixture
            .crew
            .update_project(UpdateCrewProject {
                project: fixture.project.clone(),
                machine_command: Some(command.to_owned()),
                ..UpdateCrewProject::default()
            })
            .await
            .unwrap();
    }

    #[tokio::test]
    async fn agents_see_who_holds_a_build_slot_and_not_the_command() {
        let fixture = fixture().await;
        let builds = fixture.root.join("builds");
        std::fs::create_dir_all(&builds).unwrap();
        let lock = std::fs::File::create(builds.join("slot-1.lock")).unwrap();
        lock.try_lock().unwrap();
        let note = json!({"account": "Another", "command": "make secret", "since": 1});
        std::fs::write(builds.join("slot-1.json"), note.to_string()).unwrap();
        let host = HostJobs::new(Some(fixture.root.join("jobs-instances")), Some(builds));
        host.recover().await;
        fixture.crew.bind_host_jobs(host);

        let person = fixture.crew.machines(&fixture.project).await.unwrap();
        let label = person.build_slots.running[0].label.as_deref();
        assert_eq!(label, Some("make secret"));
        let told = fixture.lead("machines", json!({})).await.unwrap();
        assert_eq!(told["buildSlots"]["running"][0]["name"], "Another");
        assert!(!told.to_string().contains("secret"), "{told}");
    }

    #[tokio::test]
    async fn runs_the_projects_command_in_its_folder() {
        let fixture = fixture().await;
        let none = fixture.crew.machines(&fixture.project).await.unwrap();
        assert!(!none.has_command && none.machines.is_empty() && none.checked_at.is_none());
        assert_eq!(none.build_slots.slots, 2);

        with_command(
            &fixture,
            "printf '{\"machines\":[{\"name\":\"%s\"}]}' \"$(basename \"$PWD\")\"",
        )
        .await;
        let machines = fixture.crew.machines(&fixture.project).await.unwrap();
        assert_eq!(machines.problem, None);
        assert!(machines.has_command && machines.checked_at.is_some());
        assert_eq!(machines.machines[0].name, "repo");
        let told = fixture.lead("machines", json!({})).await.unwrap();
        assert_eq!(told["machines"][0]["name"], "repo");
        assert!(told["about"].as_str().unwrap().contains("do not"), "{told}");

        // Another command is run at once, whatever was said before.
        with_command(&fixture, "echo nothing here >&2; exit 3").await;
        let failed = fixture.crew.machines(&fixture.project).await.unwrap();
        assert_eq!(
            failed.problem.as_deref(),
            Some("the command ended with code 3: nothing here")
        );
        assert!(failed.machines.is_empty());

        // What the agents' tool tells of a failure holds nothing that looks like a secret.
        with_command(
            &fixture,
            "echo \"token=$(printf 'ghp_%s' 0123456789abcdefghij)\" >&2; exit 1",
        )
        .await;
        let told = fixture.lead("machines", json!({})).await.unwrap();
        let problem = told["problem"].as_str().unwrap();
        assert!(
            problem.contains("left out") && !problem.contains("ghp_"),
            "{told}"
        );
    }
}

#[test]
fn the_last_line_said_is_left_out_with_the_private_key_it_belongs_to() {
    let body = "MIIEvQIBADANBgkqhkiG9w0BAQEFAASCBKcwggSjAgEAAoIBAQC7aB3dE5fG7hJ9";
    let left_out = Some("(its last line looks like it holds a secret and is left out)");
    // A line of the key's body, which alone may not look like a secret.
    let printed = format!("could not read the key:\n-----BEGIN PRIVATE KEY-----\n{body}\n\n");
    assert_eq!(report::last_said(&printed), left_out);
    assert_eq!(
        report::last_said(&format!("cut off\n{body}\n{body}")),
        left_out
    );
    assert_eq!(
        report::last_said("ssh: connection refused\n"),
        Some("ssh: connection refused")
    );
    assert_eq!(report::last_said(" \n"), None);
}
