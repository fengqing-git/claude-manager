//! The people of a project from a phone: cards, pictures, the handbook, folders, limits.

use base64::Engine;
use base64::engine::general_purpose::STANDARD;
use cm_remote::api::{ApiError, CrewRefusal, running_hash};
use serde_json::{Value, json};

use crate::setup::Crewed;

const SECRET_NOTE: &str = "password = hunter2hunter2hunter2";

fn card(name: &str, worker: &Value) -> Value {
    json!({"name": name, "worker": worker, "isLead": false, "seats": 2})
}

fn member<'a>(project: &'a Value, name: &str) -> Option<&'a Value> {
    let members = project["members"].as_array()?;
    members.iter().find(|one| one["name"] == name)
}

async fn upload(crewed: &mut Crewed, owner: Value, bytes: &[u8]) -> Value {
    let begun = crewed
        .call(
            "crew.beginImage",
            json!({"for": owner, "mediaType": "image/png", "bytes": bytes.len()}),
        )
        .await;
    let part = json!({
        "upload": begun["upload"], "offset": 0, "data": STANDARD.encode(bytes),
        "sha256": running_hash(bytes),
    });
    crewed.call("image.part", part).await;
    begun["upload"].clone()
}

#[tokio::test(flavor = "multi_thread")]
async fn a_project_and_its_people_change_from_a_phone() {
    let mut crewed = Crewed::with_full_access().await;
    let project = crewed.whole.project().await.id;
    let overview = crewed.overview().await;
    let worker = |name: &str| {
        let workers = overview["workers"].as_array().unwrap();
        workers.iter().find(|one| one["name"] == name).unwrap()["worker"].clone()
    };
    let (lucky, codex) = (worker("Lucky"), worker("Codex"));

    // Cards: added once, changed, held, moved, taken away.
    let add = json!({"key": "m1", "project": project, "member": card("後端", &lucky)});
    crewed.call("crew.addMember", add.clone()).await;
    let after = crewed.call("crew.addMember", add).await;
    assert_eq!(after["members"].as_array().unwrap().len(), 2, "{after}");
    let add = json!({"key": "m2", "project": project, "member": card("前端", &codex)});
    let after = crewed.call("crew.addMember", add).await;
    let back = member(&after, "後端").unwrap()["id"].clone();
    let front = member(&after, "前端").unwrap()["id"].clone();
    let mut changed = card("後端二", &lucky);
    changed["note"] = json!("Only the server.");
    let update = json!({"project": project, "id": back, "member": changed});
    let after = crewed.call("crew.updateMember", update).await;
    assert_eq!(
        member(&after, "後端二").unwrap()["note"],
        "Only the server."
    );
    let moved = json!({"project": project, "member": front, "before": back});
    let after = crewed.call("crew.moveMember", moved).await;
    let order: Vec<&Value> = after["members"]
        .as_array()
        .unwrap()
        .iter()
        .map(|one| &one["id"])
        .collect();
    let at = |id: &Value| order.iter().position(|one| *one == id).unwrap();
    assert!(at(&front) < at(&back), "{after}");
    let mut noted = card("後端二", &lucky);
    noted["note"] = json!(SECRET_NOTE);
    let update = json!({"project": project, "id": back, "member": noted});
    let refusal = crewed.refused("crew.updateMember", update).await;
    assert!(
        matches!(
            &refusal,
            ApiError::Crew {
                reason: CrewRefusal::Secret,
                ..
            }
        ),
        "{refusal:?}"
    );

    // A picture of its own, read back small, and taken away.
    let png = STANDARD.decode(crate::crew_chat::picture(9)).unwrap();
    let owner = json!({"kind": "member", "project": project, "member": back});
    let picture = upload(&mut crewed, owner, &png).await;
    let set = json!({
        "project": project, "member": back, "upload": picture,
        "crop": {"x": 0, "y": 0, "size": 2},
    });
    crewed.call("crew.setMemberImage", set).await;
    let image = json!({"project": project, "member": back});
    let read = crewed.call("crew.memberImage", image.clone()).await;
    assert!(read["picture"]["data"].is_string(), "{read}");
    let same = json!({"project": project, "member": back, "version": read["version"]});
    let unchanged = crewed.call("crew.memberImage", same).await;
    assert!(unchanged.get("picture").is_none(), "{unchanged}");
    crewed.call("crew.setMemberImage", image.clone()).await;
    let none = crewed.call("crew.memberImage", image).await;
    assert!(none.get("picture").is_none(), "{none}");

    // What a card may choose, its handbook, its limits.
    let choices = crewed
        .call("crew.memberChoices", json!({"worker": lucky}))
        .await;
    assert!(
        !choices["models"].as_array().unwrap().is_empty(),
        "{choices}"
    );
    let set = json!({"project": project, "text": "Run the tests."});
    crewed.call("crew.setHandbook", set).await;
    let handbook = crewed
        .call("crew.handbook", json!({"project": project}))
        .await;
    assert_eq!(handbook["text"], "Run the tests.", "{handbook}");
    assert!(handbook.get("before").is_none(), "{handbook}");
    let update = json!({
        "project": project, "name": "Web", "askBeforeLanding": true,
        "capacities": [{"name": "建置", "limit": 1}],
    });
    let after = crewed.call("crew.updateProject", update).await;
    assert_eq!(
        (&after["name"], &after["askBeforeLanding"]),
        (&json!("Web"), &json!(true))
    );
    assert_eq!(after["capacities"][0]["limit"], 1);
    // The crew's tests read no memory of this computer.
    let usage = crewed.refused("crew.hostUsage", json!({})).await;
    assert_eq!(usage, ApiError::Internal);

    let remove = json!({"project": project, "member": front});
    let after = crewed.call("crew.removeMember", remove).await;
    assert!(member(&after, "前端").is_none(), "{after}");
    crewed
        .call("crew.deleteProject", json!({"project": project}))
        .await;
    assert_eq!(crewed.overview().await["projects"], json!([]));
    crewed.assert_kept_to_itself(&[SECRET_NOTE.to_owned()]);
    crewed.whole.stop().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_picture_goes_with_what_a_phone_says_to_a_goal() {
    let mut crewed = Crewed::with_full_access().await;
    let project = crewed.whole.project().await.id;
    let png = STANDARD.decode(crate::crew_chat::picture(3)).unwrap();
    let owner = json!({"kind": "project", "project": project});
    let uploaded = upload(&mut crewed, owner, &png).await;
    let added = crewed
        .call("crew.finishImage", json!({"upload": uploaded}))
        .await;
    let start = json!({
        "key": "g1", "project": project, "text": "", "images": [added["id"]],
    });
    let goal = crewed.call("crew.startGoal", start).await;
    let id = goal["id"].as_str().unwrap().to_owned();
    let led = crewed
        .until("crew.goal", json!({"goal": id}), |goal| {
            goal["isChatLive"] == true
        })
        .await;
    let chat: cm_proto::chat::ChatRef = serde_json::from_value(led["chat"].clone()).unwrap();
    let lead = crewed.whole.conversation(&chat).await;
    lead.lines(crate::crew_chat::hello());
    crate::crew_chat::attached(&lead, 0, 1).await;
    let stop = json!({"goal": id, "key": "k", "text": "x", "images": ["../x"]});
    crewed.refused("crew.sendGoal", stop).await;

    // Sent again because its answer was lost, the picture is gone with the first: it was said.
    let owner = json!({"kind": "goal", "goal": id});
    let uploaded = upload(&mut crewed, owner, &png).await;
    let added = crewed
        .call("crew.finishImage", json!({"upload": uploaded}))
        .await;
    let mut say = json!({"goal": id, "key": "k2", "text": "Look.", "images": [added["id"]]});
    crewed.call("crew.sendGoal", say.clone()).await;
    let again = crewed.call("crew.sendGoal", say.clone()).await;
    assert_eq!(again["id"], id.as_str(), "{again}");
    say["text"] = json!("Look there.");
    assert_eq!(
        crewed.refused("crew.sendGoal", say).await,
        ApiError::Invalid {
            field: "key".into()
        },
        "a key is one message's"
    );
    crewed.whole.stop().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn words_a_conversation_would_never_take_do_not_stand_before_those_it_does() {
    let mut crewed = Crewed::with_full_access().await;
    let project = crewed.whole.project().await;
    let lead = crewed.whole.goal(&project.id, "Fix the login page").await;
    let goal = lead.goal.id.clone();
    for (key, text) in [("c1", "ring\u{7}"), ("c2", "out\u{1b}[201~ of the paste")] {
        let refusal = crewed
            .refused(
                "crew.sendGoal",
                json!({"goal": goal, "key": key, "text": text}),
            )
            .await;
        assert_eq!(
            refusal,
            ApiError::Crew {
                reason: CrewRefusal::Control,
                field: Some("text".into()),
                line: None
            },
            "{text:?}"
        );
    }
    let start = json!({"key": "c3", "project": project.id, "text": "/clear"});
    assert_eq!(
        crewed.refused("crew.startGoal", start).await,
        ApiError::Unsupported {
            what: "slashCommand".into()
        }
    );
    let now = crewed.overview().await;
    assert_eq!(now["goals"].as_array().unwrap().len(), 1, "{now}");
    // A path at the start makes no command of them.
    let words = json!({"goal": goal, "key": "c4", "text": "/srv/site/ is empty.\r\nGo on."});
    crewed.call("crew.sendGoal", words).await;
    crate::crew_chat::entered(&lead.chat, "/srv/site/ is empty.\nGo on.").await;
    crewed.whole.stop().await;
}
