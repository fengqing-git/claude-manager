//! Who gets what as a goal starts or moves: a lead's tools only for its own run, checked on
//! every call and closed once the run ends; one member's last place taken by one goal only;
//! and a folder the team no longer has given to nobody.

use cm_daemon::testing::open_lead_tools;
use cm_proto::{TeamGoalState, UpdateTeam, method};
use serde_json::json;

use crate::common::{canonical, project_dir, share};
use crate::support::{LIMIT, Leads, Setup, answered, entered, failed, hello, is_running};

#[tokio::test(flavor = "multi_thread")]
async fn a_leads_tools_close_once_its_run_ends() {
    let mut leads = Leads::start(Setup::default()).await;
    let goal = leads.start_goal("Fix the login page").await;
    let chat = goal.chat.clone().unwrap();
    let work = leads.conversation(&chat).await;
    work.lines(hello());
    leads.goal_event(&goal.id, is_running).await;
    entered(&work, "Fix the login page").await;
    work.lines(answered("t1", "Fix the login page", "On it."));
    let server = work.lead_server().unwrap();
    let data = leads.daemon.paths.data_dir().to_owned();
    let mut tools = open_lead_tools(&data, leads.work, &server, Some(&chat.session))
        .await
        .unwrap()
        .unwrap();
    let roles = tools.call("roles", json!({})).await.unwrap();
    assert_ne!(roles["isError"], true, "{roles}");
    leads.record(&chat.session);
    work.lines(failed("t2", "Go on", LIMIT));
    let personal_chat = Leads::chat_instance(leads.personal);
    leads
        .goal_event(&goal.id, |goal| {
            goal.chat
                .as_ref()
                .is_some_and(|chat| chat.instance == personal_chat)
        })
        .await;
    // Work's run is over: its connection ends, and no call gets through it.
    let after = tools.call("roles", json!({})).await;
    assert!(
        after.as_ref().is_err() || after.as_ref().unwrap()["isError"] == true,
        "{after:?}"
    );
    assert!(
        open_lead_tools(&data, leads.work, &server, Some(&chat.session))
            .await
            .unwrap()
            .is_err(),
        "Work may not connect again"
    );
    assert!(
        open_lead_tools(&data, leads.personal, &server, Some(&chat.session))
            .await
            .unwrap()
            .is_ok(),
        "the lead that runs it now may"
    );
    leads.stop().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn two_goals_starting_at_once_never_share_one_members_last_place() {
    let leads = Leads::start(Setup {
        leads: vec![("Work", 1), ("Personal", 1)],
        ..Setup::default()
    })
    .await;
    let (first, second) = tokio::join!(leads.start_goal("Goal A"), leads.start_goal("Goal B"));
    let names = [
        first.lead.map(|lead| lead.name),
        second.lead.map(|lead| lead.name),
    ];
    assert!(
        names.contains(&Some("Work".to_owned())) && names.contains(&Some("Personal".to_owned())),
        "one each: {names:?}"
    );
    leads.stop().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_folder_the_team_no_longer_has_is_given_to_nobody() {
    let mut leads = Leads::start(Setup {
        is_personal_shared: false,
        ..Setup::default()
    })
    .await;
    let goal = leads.start_goal("Fix the login page").await;
    let work = leads.conversation(goal.chat.as_ref().unwrap()).await;
    work.lines(hello());
    leads.goal_event(&goal.id, is_running).await;
    entered(&work, "Fix the login page").await;
    let other = project_dir();
    share(&leads.cli, other.path(), leads.work).await;
    leads
        .cli
        .call::<method::TeamsUpdate>(UpdateTeam {
            team: leads.team.id.clone(),
            name: None,
            folders: Some(vec![canonical(other.path()).to_str().unwrap().to_owned()]),
            rules: None,
            factory_running: None,
        })
        .await
        .unwrap();
    work.lines(failed("t1", "Fix the login page", LIMIT));
    let waiting = leads
        .goal_event(&goal.id, |goal| goal.state == TeamGoalState::WaitingLead)
        .await;
    assert!(waiting.chat.is_none(), "Personal does not take it");
    let folders = leads.cli.call::<method::FolderList>(()).await.unwrap();
    let project = canonical(leads.project.path()).to_str().unwrap().to_owned();
    let folder = folders
        .iter()
        .find(|folder| folder.path == project)
        .unwrap();
    assert!(
        !folder.instances.contains(&leads.personal),
        "not given to Personal"
    );
    leads.stop().await;
}
