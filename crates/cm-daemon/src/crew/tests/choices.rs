//! The model and effort a task is given: what is written for it, what its card names, and what
//! an agent CLI from the catalog does not take.

use cm_proto::{AddCrewMember, CrewMember, NewCrewMember, TeamMemberRef, UpdateCrewMember};
use cm_store::HostAgentRecord;
use jiff::Timestamp;
use pretty_assertions::assert_eq;
use serde_json::{Value, json};

use super::{Fixture, card, fixture};

/// A model and an effort as they are named somewhere.
type Named<'a> = (Option<&'a str>, Option<&'a str>);

fn owned((model, effort): Named<'_>) -> (Option<String>, Option<String>) {
    (model.map(str::to_owned), effort.map(str::to_owned))
}

/// `item` as a pilot writes it, naming these.
fn written(mut item: Value, (model, effort): Named<'_>) -> Value {
    for (field, named) in [("model", model), ("effort", effort)] {
        if let Some(named) = named {
            item[field] = json!(named);
        }
    }
    item
}

fn worker(agent: &str) -> TeamMemberRef {
    TeamMemberRef::Agent(agent.into())
}

/// A card done by `worker`, naming these.
fn naming(name: &str, worker: TeamMemberRef, named: Named<'_>) -> NewCrewMember {
    let (model, effort) = owned(named);
    NewCrewMember {
        model,
        effort,
        ..card(name, worker, 1)
    }
}

impl Fixture {
    /// Registers an agent of the catalog's `cli`, with a model of its own or none.
    pub(in crate::crew) async fn register(&self, id: &str, cli: &str, model: Option<&str>) {
        let record = HostAgentRecord {
            id: id.into(),
            name: format!("{cli} {id}"),
            kind: "cli".into(),
            cli: Some(cli.into()),
            program: "/usr/bin/true".into(),
            args: Vec::new(),
            model: model.map(str::to_owned),
            effort: None,
            concurrency: 1,
            version: None,
            created_at: Timestamp::UNIX_EPOCH,
            codex_home: None,
        };
        self.store
            .call(move |store| store.add_host_agent(&record))
            .await
            .unwrap();
        self.crew.reload_agents().await.unwrap();
    }

    async fn add_card(&self, member: NewCrewMember) -> Result<(), String> {
        let project = self.project.clone();
        let added = self.crew.add_member(AddCrewMember { project, member });
        added.await.map(|_| ()).map_err(|error| error.message)
    }

    /// The card once `member` is written on it, or why that is refused.
    async fn change_card(&self, id: &str, member: NewCrewMember) -> Result<CrewMember, String> {
        let (project, id) = (self.project.clone(), id.to_owned());
        let update = UpdateCrewMember {
            project,
            id: id.clone(),
            member,
        };
        let changed = self.crew.update_member(update).await;
        let mut cards = changed.map_err(|error| error.message)?.members.into_iter();
        Ok(cards.find(|card| card.id == id).unwrap())
    }

    /// What the task's row names.
    async fn names(&self, task: &str) -> (Option<String>, Option<String>) {
        let task = self.view(task).await;
        (task.model, task.effort)
    }
}

#[tokio::test(start_paused = true)]
async fn a_task_is_refused_what_its_members_cli_does_not_take() {
    let fixture = fixture().await;
    for (id, cli, name, own) in [
        ("a1cli", "cline", "Cline", None),
        ("a2cur", "cursor", "Cursor", None),
        ("a3amp", "amp", "Amp", None),
        ("a4amp", "amp", "Set Amp", Some("p/own")),
        ("a5dsh", "deepseek-harness", "Harness", None),
        ("a6ope", "opencode", "OpenCode", None),
    ] {
        fixture.register(id, cli, own).await;
        fixture.add(name, worker(id), 1).await;
    }
    let levels = "Cline takes: none, low, medium, high, xhigh";
    for (member, named, why) in [
        ("Cline", (Some("sonnet"), None), "Cline takes no model"),
        ("Cline", (None, Some("max")), levels),
        ("Cursor", (Some("gpt-6"), None), "Cursor CLI takes no model"),
        ("Cursor", (None, Some("high")), "takes no reasoning effort"),
        ("Amp", (None, Some("high")), "only together with a model"),
        (
            "Harness",
            (None, Some("high")),
            "only together with a model",
        ),
        (
            "OpenCode",
            (Some("p/one#high"), None),
            "effort is named apart",
        ),
    ] {
        let row = fixture.start_row(member, written(json!({}), named)).await;
        let error = row["error"].as_str().unwrap_or_default();
        assert!(error.contains(why), "{member} {named:?}: {row}");
        assert!(row.get("id").is_none(), "no task is made: {row}");
    }
    for (member, named) in [
        ("Cline", (None, Some("xhigh"))),
        ("Amp", (Some("p/one"), Some("high"))),
        ("Set Amp", (None, Some("low"))),
        ("OpenCode", (Some("p/one"), None)),
        // What another agent takes, it says itself.
        ("Codex", (None, Some("high"))),
    ] {
        let task = fixture.start_with(member, written(json!({}), named)).await;
        assert_eq!(fixture.names(&task).await, owned(named), "{member}");
    }
}

#[tokio::test(start_paused = true)]
async fn a_cards_effort_goes_to_no_other_model() {
    let fixture = fixture().await;
    fixture.register("a1ope", "opencode", Some("p/own")).await;
    let account = TeamMemberRef::Account(fixture.other);
    for (name, who, named) in [
        ("Max", account, (Some("opus"), Some("max"))),
        ("Mini", worker("a0001"), (Some("gpt-6-mini"), Some("high"))),
        ("Open", worker("a1ope"), (None, Some("high"))),
    ] {
        let member = naming(name, who, named);
        fixture.add_card(member).await.unwrap();
    }
    for (member, named, given) in [
        ("Max", (None, None), (Some("opus"), Some("max"))),
        ("Max", (Some("opus"), None), (Some("opus"), Some("max"))),
        ("Max", (Some("sonnet"), None), (Some("sonnet"), None)),
        (
            "Max",
            (Some("sonnet"), Some("low")),
            (Some("sonnet"), Some("low")),
        ),
        ("Mini", (Some("gpt-6"), None), (Some("gpt-6"), None)),
        ("Open", (None, None), (None, Some("high"))),
        // The model its tasks run with anyway.
        ("Open", (Some("p/own"), None), (Some("p/own"), Some("high"))),
        ("Open", (Some("p/one"), None), (Some("p/one"), None)),
    ] {
        let row = fixture.start_row(member, written(json!({}), named)).await;
        let task = row["id"].as_str().unwrap_or_else(|| panic!("{row}"));
        assert_eq!(
            fixture.names(task).await,
            owned(given),
            "{member} {named:?}"
        );
        // The pilot hears of it.
        let warnings = row["warnings"].to_string();
        let is_told = warnings.contains("goes only with the model it was chosen for");
        assert_eq!(is_told, given.1.is_none(), "{member} {named:?}: {row}");
    }
}

#[tokio::test(start_paused = true)]
async fn a_card_is_refused_what_its_cli_does_not_take() {
    let fixture = fixture().await;
    fixture.register("a1cli", "cline", None).await;
    fixture.register("a2amp", "amp", None).await;
    let id = fixture.add("Amp", worker("a2amp"), 1).await;
    for (agent, named, why) in [
        ("a1cli", (Some("sonnet"), None), "Cline takes no model"),
        ("a1cli", (None, Some("max")), "is not an effort Cline takes"),
        ("a2amp", (None, Some("high")), "only together with a model"),
        ("a2amp", (Some("p/one#high"), None), "effort is named apart"),
    ] {
        let card = json!({"name": "New", "worker": format!("agent:{agent}"), "reason": "Fits."});
        let lineup = json!({"intro": "One more.", "cards": [written(card, named)]});
        let refused = [
            fixture
                .add_card(naming("New", worker(agent), named))
                .await
                .unwrap_err(),
            fixture
                .change_card(&id, naming("Amp", worker(agent), named))
                .await
                .unwrap_err(),
            fixture.lead("propose_lineup", lineup).await.unwrap_err(),
        ];
        for error in refused {
            assert!(error.contains(why), "{agent} {named:?}: {error}");
        }
    }
    let named = (Some("p/one"), Some("high"));
    let taken = naming("Amp", worker("a2amp"), named);
    let kept = fixture.change_card(&id, taken).await.unwrap();
    assert_eq!((kept.model, kept.effort), owned(named));
}

/// Cards from before they were checked name what no run was ever given.
#[tokio::test(start_paused = true)]
async fn what_an_older_card_names_and_its_cli_does_not_take_is_left_out() {
    let fixture = fixture().await;
    fixture.register("a1cli", "cline", None).await;
    let id = fixture.add("Cline", worker("a1cli"), 1).await;
    let older = (Some("sonnet"), Some("max"));
    let kept = fixture.crew.change_project(&fixture.project, |project| {
        let mut cards = project.view.members.iter_mut();
        let card = cards.find(|card| card.id == id).unwrap();
        (card.model, card.effort) = owned(older);
        Ok(())
    });
    kept.await.unwrap();

    let row = fixture.start_row("Cline", json!({})).await;
    let task = row["id"].as_str().unwrap_or_else(|| panic!("{row}"));
    assert_eq!(fixture.names(task).await, (None, None));
    let warnings = row["warnings"].to_string();
    for left in ["names the model sonnet", "names the effort max"] {
        assert!(warnings.contains(left), "{row}");
    }
    let task = fixture.start("Codex").await;
    let fork = json!({"task": task, "direction": "The other way.", "member": "Cline"});
    let forked = fixture.lead("fork", fork).await.unwrap();
    let forked = forked["task"]["id"].as_str().unwrap();
    assert_eq!(fixture.names(forked).await, (None, None));
    let to = json!({"task": task, "member": "Cline"});
    fixture.lead("move", to).await.unwrap();
    assert_eq!(fixture.names(&task).await, (None, None));

    // The rest of the card can be changed as it is, and what is new on it is checked.
    let card = |named| NewCrewMember {
        note: Some("Small fixes.".into()),
        ..naming("Cline", worker("a1cli"), named)
    };
    let kept = fixture.change_card(&id, card(older)).await.unwrap();
    assert_eq!(kept.note.as_deref(), Some("Small fixes."));
    assert_eq!((kept.model, kept.effort), (None, None));
    let error = fixture.change_card(&id, card(older)).await.unwrap_err();
    assert!(error.contains("Cline takes no model"), "{error}");
}
