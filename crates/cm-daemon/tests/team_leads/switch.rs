//! Starting a goal on the first lead that can take it, and moving it on a usage limit: the same
//! session on the next lead, a new conversation from a brief when sync is off, and waiting
//! when nobody can take it.

use cm_daemon::testing::{admits_lead_server, ready_and_hello};
use cm_proto::{
    Event, TeamActivityWhat, TeamGoalState, TeamHandoverCause, TeamMemberRef, UpdateTeamGoal,
    method,
};

use crate::common::{canonical, next_event};
use crate::support::{LIMIT, Leads, Setup, answered, entered, failed, hello, is_running};

const OTHER_SESSION: &str = "5a6b7c8d-9e0f-4a1b-8c2d-3e4f5a6b7c8d";

#[tokio::test(flavor = "multi_thread")]
async fn a_goal_starts_on_the_first_lead_that_can_take_it() {
    let mut leads = Leads::start(Setup {
        leads: vec![("Work", 1), ("Personal", 1)],
        ..Setup::default()
    })
    .await;
    let goal = leads
        .start_goal("Fix the login page\n\nIt loops on Safari.")
        .await;
    assert_eq!(goal.title, "Fix the login page");
    assert_eq!(
        goal.folder.as_deref(),
        Some(canonical(leads.project.path()).to_str().unwrap()),
        "the folder it works in"
    );
    assert_eq!(goal.state, TeamGoalState::Starting);
    assert_eq!(goal.lead.as_ref().unwrap().name, "Work");
    let chat = goal.chat.clone().unwrap();
    assert_eq!(chat.instance, Leads::chat_instance(leads.work));
    assert_eq!(goal.session.as_deref(), Some(chat.session.as_str()));
    let work = leads.conversation(&chat).await;
    let started = work.started_with();
    assert_eq!(started["isResumed"], false);
    assert_eq!(started["session"], chat.session.as_str());
    let instructions = started["leadInstructions"].as_str().unwrap();
    assert!(
        instructions.contains("lead (監工) of the team \"App\""),
        "{instructions}"
    );
    assert!(instructions.contains("Work"));
    let server = work.lead_server().unwrap();
    assert_eq!(
        server,
        format!("builtin:team/lead/{}", leads.team.id),
        "nothing secret in it"
    );
    let data = leads.daemon.paths.data_dir();
    let session = Some(chat.session.as_str());
    assert_eq!(
        admits_lead_server(data, leads.work, &server, session),
        Some(Ok(goal.id.clone()))
    );
    assert!(
        admits_lead_server(data, leads.personal, &server, session)
            .unwrap()
            .is_err(),
        "only the lead's own account"
    );
    assert!(
        admits_lead_server(data, leads.work, &server, Some(OTHER_SESSION))
            .unwrap()
            .is_err(),
        "only the lead's own conversation, not another in the same Linux"
    );
    assert!(
        admits_lead_server(data, leads.work, &server, None)
            .unwrap()
            .is_err(),
        "not from a Linux that does not say which conversation asks"
    );
    work.lines(hello());
    leads.goal_event(&goal.id, is_running).await;
    entered(&work, "Fix the login page").await;
    // Work runs as many main conversations as it may: the next goal goes to Personal.
    let second = leads.start_goal("Write the release notes").await;
    assert_eq!(second.lead.as_ref().unwrap().name, "Personal");
    assert_eq!(
        second.chat.unwrap().instance,
        Leads::chat_instance(leads.personal)
    );
    let team = leads.daemon.client().await;
    let shown = team
        .call::<method::TeamsList>(())
        .await
        .unwrap()
        .into_iter()
        .find(|team| team.id == leads.team.id)
        .unwrap();
    let running: Vec<(TeamMemberRef, u32)> = shown.roles[0]
        .members
        .iter()
        .map(|member| (member.worker.clone(), member.running))
        .collect();
    assert_eq!(
        running,
        [
            (TeamMemberRef::Account(leads.work), 1),
            (TeamMemberRef::Account(leads.personal), 1)
        ],
        "each lead runs one"
    );
    // The members' view says which goals each account leads, and counts them as its work.
    let workers = team.call::<method::TeamsWorkers>(()).await.unwrap();
    let work = workers
        .iter()
        .find(|worker| worker.worker == TeamMemberRef::Account(leads.work))
        .unwrap();
    assert_eq!(work.goals, [goal.id.as_str()]);
    assert_eq!(
        work.leading,
        [cm_proto::TeamGoalRef {
            team: leads.team.id.clone(),
            goal: goal.id.clone()
        }]
    );
    assert_eq!(work.state, cm_proto::TeamWorkerState::Working);
    let lead_role = work
        .assignments
        .iter()
        .find(|assignment| assignment.role == "lead")
        .unwrap();
    assert_eq!(lead_role.running, 1);
    leads.stop().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_usage_limit_moves_the_same_session_to_the_next_lead() {
    let mut leads = Leads::start(Setup::default()).await;
    let goal = leads.start_goal("Fix the login page").await;
    let chat = goal.chat.clone().unwrap();
    let work = leads.conversation(&chat).await;
    work.lines(hello());
    leads.goal_event(&goal.id, is_running).await;
    entered(&work, "Fix the login page").await;
    work.lines(answered("t1", "Fix the login page", "On it."));
    leads.record(&chat.session);
    work.lines(failed("t2", "How far is it?", LIMIT));
    let personal_chat = Leads::chat_instance(leads.personal);
    let moved = leads
        .goal_event(&goal.id, |goal| {
            goal.chat
                .as_ref()
                .is_some_and(|chat| chat.instance == personal_chat)
        })
        .await;
    assert_eq!(moved.session, goal.session, "the same conversation goes on");
    assert_eq!(moved.chat.as_ref().unwrap().session, chat.session);
    assert_eq!(moved.lead.as_ref().unwrap().name, "Personal");
    let change = moved.lead_changes.last().unwrap();
    assert_eq!(change.from.as_ref().unwrap().name, "Work");
    assert_eq!(change.to.name, "Personal");
    assert_eq!(change.cause, Some(TeamHandoverCause::FiveHourLimit));
    assert!(!change.context_lost);
    assert!(work.is_closed(), "Work's Claude Code ended");
    let activity = next_event(&mut leads.events, |event| {
        matches!(event, Event::TeamsActivity(batch) if batch.entries.iter().any(|entry| matches!(entry.what, TeamActivityWhat::LeadChanged { .. })))
    })
    .await;
    let Event::TeamsActivity(batch) = activity else {
        unreachable!()
    };
    let entry = batch.entries.last().unwrap();
    assert_eq!(entry.goal.as_deref(), Some(goal.id.as_str()));
    assert_eq!(entry.worker.as_ref().unwrap().name, "Personal");
    assert!(matches!(
        &entry.what,
        TeamActivityWhat::LeadChanged { from: Some(from), cause: Some(TeamHandoverCause::FiveHourLimit) } if from.name == "Work"
    ));
    let personal = leads.conversation(moved.chat.as_ref().unwrap()).await;
    let started = personal.started_with();
    assert_eq!(started["isResumed"], true);
    assert_eq!(started["session"], chat.session.as_str());
    personal.lines(ready_and_hello());
    entered(
        &personal,
        "[Lead handed over from Work to Personal: Work reached its usage limit] Continue where you left off.",
    )
    .await;
    let old = leads.daemon.paths.data_dir();
    assert!(
        cm_daemon::testing::admits_lead_server(
            old,
            leads.work,
            &work.lead_server().unwrap(),
            Some(&chat.session)
        )
        .unwrap()
        .is_err(),
        "Work's run gave its grant back"
    );
    leads.stop().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn without_another_lead_the_goal_waits_for_one() {
    let mut leads = Leads::start(Setup {
        leads: vec![("Work", 2)],
        ..Setup::default()
    })
    .await;
    let goal = leads.start_goal("Fix the login page").await;
    let work = leads.conversation(goal.chat.as_ref().unwrap()).await;
    work.lines(hello());
    leads.goal_event(&goal.id, is_running).await;
    entered(&work, "Fix the login page").await;
    work.lines(failed("t1", "Fix the login page", LIMIT));
    let waiting = leads
        .goal_event(&goal.id, |goal| goal.state == TeamGoalState::WaitingLead)
        .await;
    let why = waiting.waiting.unwrap();
    assert_eq!(why.worker.unwrap().name, "Work");
    assert!(why.until.is_some(), "until when Work is kept away");
    assert!(waiting.chat.is_none());
    assert!(work.is_closed());
    leads.stop().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn without_sync_the_next_lead_starts_over_from_a_brief() {
    let mut leads = Leads::start(Setup {
        is_personal_synced: false,
        ..Setup::default()
    })
    .await;
    let goal = leads.start_goal("Fix the login page").await;
    let chat = goal.chat.clone().unwrap();
    let work = leads.conversation(&chat).await;
    work.lines(hello());
    leads.goal_event(&goal.id, is_running).await;
    entered(&work, "Fix the login page").await;
    work.lines(answered("t1", "Fix the login page", "On it."));
    work.lines(failed("t2", "Go on", LIMIT));
    let personal_chat = Leads::chat_instance(leads.personal);
    let moved = leads
        .goal_event(&goal.id, |goal| {
            goal.chat
                .as_ref()
                .is_some_and(|chat| chat.instance == personal_chat)
        })
        .await;
    let new_session = moved.chat.as_ref().unwrap().session.clone();
    assert_ne!(new_session, chat.session, "a new conversation");
    assert_eq!(moved.session.as_deref(), Some(new_session.as_str()));
    let change = moved.lead_changes.last().unwrap();
    assert!(change.context_lost);
    assert_eq!(change.cause, Some(TeamHandoverCause::FiveHourLimit));
    let personal = leads.conversation(moved.chat.as_ref().unwrap()).await;
    assert_eq!(personal.started_with()["isResumed"], false);
    personal.lines(hello());
    let brief = entered(&personal, "[Lead handed over from Work").await;
    assert!(
        brief.contains("its conversation could not come along"),
        "{brief}"
    );
    assert!(brief.contains("Goal: Fix the login page"), "{brief}");
    leads.stop().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn archiving_ends_the_conversation_and_opening_takes_it_up_again() {
    let mut leads = Leads::start(Setup::default()).await;
    let goal = leads.start_goal("Fix the login page").await;
    let chat = goal.chat.clone().unwrap();
    let work = leads.conversation(&chat).await;
    work.lines(hello());
    leads.goal_event(&goal.id, is_running).await;
    entered(&work, "Fix the login page").await;
    work.lines(answered("t1", "Fix the login page", "Done."));
    let archived = leads
        .cli
        .call::<method::TeamsUpdateGoal>(UpdateTeamGoal {
            goal: goal.id.clone(),
            title: Some("Login page".into()),
            is_archived: Some(true),
        })
        .await
        .unwrap();
    assert!(archived.is_archived);
    assert_eq!(archived.title, "Login page");
    leads
        .until(&goal.id, "idle", |goal| goal.state == TeamGoalState::Idle)
        .await;
    assert!(work.is_closed(), "archiving ended its Claude Code");
    let opened = leads
        .cli
        .call::<method::TeamsOpenGoal>(cm_proto::TeamGoalTarget {
            goal: goal.id.clone(),
        })
        .await
        .unwrap();
    assert!(opened.chat.is_none(), "an archived goal is only read");
    leads
        .cli
        .call::<method::TeamsUpdateGoal>(UpdateTeamGoal {
            goal: goal.id.clone(),
            title: None,
            is_archived: Some(false),
        })
        .await
        .unwrap();
    let opened = leads
        .cli
        .call::<method::TeamsOpenGoal>(cm_proto::TeamGoalTarget {
            goal: goal.id.clone(),
        })
        .await
        .unwrap();
    assert_eq!(
        opened.chat.as_ref(),
        Some(&chat),
        "on the same lead, same session"
    );
    let again = leads.conversation(&chat).await;
    assert!(!again.is_closed());
    assert_eq!(again.started_with()["isResumed"], true);
    leads.stop().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn deleting_a_team_asks_about_its_running_goals_and_ends_them() {
    let mut leads = Leads::start(Setup::default()).await;
    let goal = leads.start_goal("Fix the login page").await;
    let work = leads.conversation(goal.chat.as_ref().unwrap()).await;
    work.lines(hello());
    leads.goal_event(&goal.id, is_running).await;
    let refused = leads
        .cli
        .call::<method::TeamsDelete>(cm_proto::DeleteTeam {
            team: leads.team.id.clone(),
            cancel: false,
        })
        .await
        .unwrap_err();
    assert_eq!(refused.code, cm_proto::ErrorCode::Busy);
    assert_eq!(refused.params["goals"], "1");
    leads
        .cli
        .call::<method::TeamsDelete>(cm_proto::DeleteTeam {
            team: leads.team.id.clone(),
            cancel: true,
        })
        .await
        .unwrap();
    assert!(work.is_closed());
    leads.stop().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_lead_that_leaves_the_role_hands_the_conversation_on() {
    let mut leads = Leads::start(Setup::default()).await;
    let goal = leads.start_goal("Fix the login page").await;
    let chat = goal.chat.clone().unwrap();
    let work = leads.conversation(&chat).await;
    work.lines(hello());
    leads.goal_event(&goal.id, is_running).await;
    entered(&work, "Fix the login page").await;
    work.lines(answered("t1", "Fix the login page", "On it."));
    leads.record(&chat.session);
    leads
        .cli
        .call::<method::TeamsSetMembers>(cm_proto::SetTeamMembers {
            team: leads.team.id.clone(),
            role: "lead".into(),
            members: vec![cm_proto::TeamMemberSetting {
                worker: TeamMemberRef::Account(leads.personal),
                concurrency: 2,
                model: None,
                effort: None,
            }],
        })
        .await
        .unwrap();
    let personal_chat = Leads::chat_instance(leads.personal);
    let moved = leads
        .goal_event(&goal.id, |goal| {
            goal.chat
                .as_ref()
                .is_some_and(|chat| chat.instance == personal_chat)
        })
        .await;
    assert_eq!(moved.chat.as_ref().unwrap().session, chat.session);
    assert_eq!(
        moved.lead_changes.last().unwrap().cause,
        Some(TeamHandoverCause::MemberRemoved)
    );
    assert!(work.is_closed());
    let personal = leads.conversation(moved.chat.as_ref().unwrap()).await;
    assert_eq!(personal.started_with()["isResumed"], true);
    leads.stop().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_record_the_library_does_not_hold_starts_over_from_a_brief() {
    let mut leads = Leads::start(Setup::default()).await;
    let goal = leads.start_goal("Fix the login page").await;
    let chat = goal.chat.clone().unwrap();
    let work = leads.conversation(&chat).await;
    work.lines(hello());
    leads.goal_event(&goal.id, is_running).await;
    entered(&work, "Fix the login page").await;
    work.lines(answered("t1", "Fix the login page", "On it."));
    // Both sync, but the conversation's record never reached this computer's library.
    work.lines(failed("t2", "Go on", LIMIT));
    let personal_chat = Leads::chat_instance(leads.personal);
    let moved = leads
        .goal_event(&goal.id, |goal| {
            goal.chat
                .as_ref()
                .is_some_and(|chat| chat.instance == personal_chat)
        })
        .await;
    let new_session = moved.chat.as_ref().unwrap().session.clone();
    assert_ne!(
        new_session, chat.session,
        "not an empty conversation under the old id"
    );
    assert!(moved.lead_changes.last().unwrap().context_lost);
    let personal = leads.conversation(moved.chat.as_ref().unwrap()).await;
    assert_eq!(personal.started_with()["isResumed"], false);
    personal.lines(hello());
    let brief = entered(&personal, "[Lead handed over from Work").await;
    assert!(brief.contains("Goal: Fix the login page"), "{brief}");
    leads.stop().await;
}

/// Each lead's Claude Code starts on its own model and effort in the 監工 role, else the
/// role's: Work on Opus at max, and Personal, which has none of its own, on the role's when
/// it takes the goal over.
#[tokio::test(flavor = "multi_thread")]
async fn each_lead_starts_on_its_own_model_and_effort_then_the_roles() {
    let mut leads = Leads::start(Setup {
        choices: vec![("Work", "opus", "max")],
        ..Setup::default()
    })
    .await;
    let lead_role = leads.team.roles[0].clone();
    leads
        .cli
        .call::<method::TeamsUpdateRole>(cm_proto::UpdateTeamRole {
            team: leads.team.id.clone(),
            role: lead_role.id.clone(),
            name: None,
            duty: None,
            avatar: lead_role.avatar.clone(),
            model: Some("sonnet".into()),
            effort: Some("low".into()),
            rules: lead_role.rules,
        })
        .await
        .unwrap();
    let goal = leads.start_goal("Fix the login page").await;
    let chat = goal.chat.clone().unwrap();
    let work = leads.conversation(&chat).await;
    let started = work.started_with();
    assert_eq!(
        (&started["model"], &started["effort"]),
        (&serde_json::json!("opus"), &serde_json::json!("max")),
        "Work's own in the role"
    );
    work.lines(hello());
    leads.goal_event(&goal.id, is_running).await;
    entered(&work, "Fix the login page").await;
    work.lines(answered("t1", "Fix the login page", "On it."));
    leads.record(&chat.session);
    work.lines(failed("t2", "How far is it?", LIMIT));
    let personal_chat = Leads::chat_instance(leads.personal);
    let moved = leads
        .goal_event(&goal.id, |goal| {
            goal.chat
                .as_ref()
                .is_some_and(|chat| chat.instance == personal_chat)
        })
        .await;
    let personal = leads.conversation(moved.chat.as_ref().unwrap()).await;
    let started = personal.started_with();
    assert_eq!(started["isResumed"], true, "the same conversation goes on");
    assert_eq!(
        (&started["model"], &started["effort"]),
        (&serde_json::json!("sonnet"), &serde_json::json!("low")),
        "the role's, not Work's"
    );
    leads.stop().await;
}
