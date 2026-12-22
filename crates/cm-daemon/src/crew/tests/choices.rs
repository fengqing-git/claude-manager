//! The model and effort a task is given: what is written for it, what its card names, and what
//! who does it does not take.

use cm_proto::{
    AddCrewMember, CrewMember, MoveCrewTask, NewCrewMember, TeamMemberRef, UpdateCrewMember,
};
use cm_store::HostAgentRecord;
use jiff::Timestamp;
use pretty_assertions::assert_eq;
use serde_json::{Value, json};

use super::{Fixture, card, fixture};
use crate::crew::actions::By;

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

/// What the answer's `row` says the task goes without.
fn left_out(row: &Value) -> Vec<&str> {
    let warnings = row["warnings"].as_array().into_iter().flatten();
    warnings
        .filter_map(Value::as_str)
        .filter(|said| said.contains(" was left out: ") || said.contains("'s card names the "))
        .collect()
}

impl Fixture {
    /// Registers an agent of the catalog's `cli`, with a model of its own or none.
    pub(in crate::crew) async fn register(&self, id: &str, cli: &str, model: Option<&str>) {
        self.keep_agent(id, ("cli", Some(cli)), model).await;
    }

    /// Registers an agent of a `kind` that is in no catalog.
    async fn register_kind(&self, id: &str, kind: &str) {
        self.keep_agent(id, (kind, None), None).await;
    }

    async fn keep_agent(&self, id: &str, (kind, cli): (&str, Option<&str>), model: Option<&str>) {
        let record = HostAgentRecord {
            id: id.into(),
            name: format!("{} {id}", cli.unwrap_or(kind)),
            kind: kind.into(),
            cli: cli.map(str::to_owned),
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

/// A program of the person's own runs with its own arguments alone, and Gemini CLI has no option
/// for an effort.
#[tokio::test(start_paused = true)]
async fn a_task_goes_without_what_its_member_is_never_given_and_the_pilot_hears_so() {
    let fixture = fixture().await;
    for (id, kind, name) in [("a1own", "custom", "Own"), ("a2gem", "gemini", "Gemini")] {
        fixture.register_kind(id, kind).await;
        fixture.add(name, worker(id), 1).await;
    }
    let no_model = "model sonnet was left out: Own's agent takes no model from a task, so the task \
                    runs with the agent's own";
    let no_effort = "effort high was left out: Own's agent takes no effort from a task, so the \
                     task runs at the default one";
    let of_gemini = "effort high was left out: Gemini's agent takes no effort from a task, so the \
                     task runs at the default one";
    let no_name = "model gpt\"6 was left out: it is not a name Claude Manager can pass on, so the \
                   task runs with the agent's own";
    let gemini = Some("gemini-3-pro");
    for (member, named, given, told) in [
        ("Own", (None, None), (None, None), [None, None]),
        (
            "Own",
            (Some("sonnet"), None),
            (None, None),
            [Some(no_model), None],
        ),
        (
            "Own",
            (Some("sonnet"), Some("high")),
            (None, None),
            [Some(no_model), Some(no_effort)],
        ),
        ("Gemini", (gemini, None), (gemini, None), [None, None]),
        (
            "Gemini",
            (gemini, Some("high")),
            (gemini, None),
            [None, Some(of_gemini)],
        ),
        (
            "Codex",
            (Some("gpt-6"), Some("high")),
            (Some("gpt-6"), Some("high")),
            [None, None],
        ),
        (
            "Codex",
            (Some("gpt\"6"), None),
            (None, None),
            [Some(no_name), None],
        ),
        (
            "Front",
            (Some("opus"), Some("max")),
            (Some("opus"), Some("max")),
            [None, None],
        ),
    ] {
        let row = fixture.start_row(member, written(json!({}), named)).await;
        let task = row["id"].as_str().unwrap_or_else(|| panic!("{row}"));
        assert_eq!(
            fixture.names(task).await,
            owned(given),
            "{member} {named:?}"
        );
        let told: Vec<&str> = told.into_iter().flatten().collect();
        assert_eq!(left_out(&row), told, "{member} {named:?}");
    }
}

#[tokio::test(start_paused = true)]
async fn each_task_of_one_call_says_what_it_goes_without() {
    let fixture = fixture().await;
    fixture.register_kind("a1own", "custom").await;
    fixture.add("Own", worker("a1own"), 2).await;
    let item = |member: &str, model: &str| {
        let task = json!({"title": "Do it", "spec": "All of it.", "member": member});
        written(task, (Some(model), None))
    };
    let tasks = [
        item("Own", "sonnet"),
        item("Codex", "gpt-6"),
        item("Own", "opus"),
    ];
    let answer = fixture.lead("start", json!({"tasks": tasks})).await;
    let rows = answer.unwrap()["tasks"].as_array().unwrap().clone();
    let said: Vec<Vec<&str>> = rows.iter().map(left_out).collect();
    assert!(
        said[0][0].starts_with("model sonnet was left out"),
        "{said:?}"
    );
    assert!(said[1].is_empty(), "{said:?}");
    assert!(
        said[2][0].starts_with("model opus was left out"),
        "{said:?}"
    );
}

/// `start` answers with the first of them alone.
#[tokio::test(start_paused = true)]
async fn what_another_variant_goes_without_is_told_with_the_first() {
    let fixture = fixture().await;
    fixture.register_kind("a1own", "custom").await;
    let own = naming("Own", worker("a1own"), (Some("sonnet"), None));
    fixture.add_card(own).await.unwrap();
    let pick = json!({"title": "Pick", "spec": "All of it.", "members": ["Codex", "Own"]});
    let answer = fixture.lead("start", json!({"tasks": [pick]})).await;
    let row = answer.unwrap()["tasks"][0].clone();
    let said = left_out(&row);
    let (other, said) = said[0].split_once(": ").unwrap();
    assert!(
        said.starts_with("Own's card names the model sonnet"),
        "{row}"
    );
    assert_eq!(fixture.view(other).await.variant.unwrap().index, 2);
    assert!(fixture.crew.noted(other).is_empty(), "nothing stays");
}

/// Such a card is kept as it is written, so whoever gives it a task is told.
#[tokio::test(start_paused = true)]
async fn what_a_card_names_in_vain_is_told_of_with_each_task_it_is_given() {
    let fixture = fixture().await;
    fixture.register_kind("a1own", "custom").await;
    let named = (Some("sonnet"), Some("high"));
    let own = naming("Own", worker("a1own"), named);
    fixture.add_card(own).await.unwrap();
    let told = [
        "Own's card names the model sonnet, which its agent does not take: the task runs with the \
         agent's own",
        "Own's card names the effort high, which its agent does not take: the task runs at the \
         default one",
    ];
    let row = fixture.start_row("Own", json!({})).await;
    assert_eq!(left_out(&row), told);
    // What is written for the task stands instead of the card's.
    let row = fixture.start_row("Own", json!({"model": "opus"})).await;
    let said = left_out(&row);
    assert!(said[0].starts_with("model opus was left out"), "{said:?}");
    assert_eq!((said.len(), said[1]), (2, told[1]));

    let mut tasks = Vec::new();
    for _ in 0..4 {
        tasks.push(fixture.start("Codex").await);
    }
    let fork = json!({"task": tasks[0], "direction": "The other way.", "member": "Own"});
    let forked = fixture.lead("fork", fork).await.unwrap();
    assert_eq!(left_out(&forked["task"]), told);
    let to = |member: &str| json!({"task": tasks[0], "member": member});
    let moved = fixture.lead("move", to("Own")).await.unwrap();
    assert_eq!(left_out(&moved["task"]), told);
    let several = json!({"tasks": tasks[1..3], "member": "Own"});
    let moved = fixture.lead("move", several).await.unwrap();
    let rows = moved["results"].as_array().unwrap();
    assert_eq!(rows.len(), 2);
    for row in rows {
        assert_eq!(left_out(row), told);
    }
    let back = fixture.lead("move", to("Codex")).await.unwrap();
    assert!(back["task"].get("warnings").is_none(), "{back}");

    // The person's own move is told of nowhere: nothing stays for a later answer.
    let params = MoveCrewTask {
        task: tasks[3].clone(),
        member: "Own".into(),
    };
    let moved = fixture.crew.move_task_by(&params, None, By::You).await;
    let moved = moved.unwrap();
    assert_eq!((moved.model, moved.effort), (None, None));
    assert!(fixture.crew.noted(&tasks[3]).is_empty());
}
