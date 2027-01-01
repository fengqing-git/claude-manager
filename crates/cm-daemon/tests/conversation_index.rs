//! `conversations.index`, `conversations.arrangeProjects` and `conversations.link` through the
//! protocol, with the simulated runtime and a temporary home folder whose Claude Code
//! conversation library the tests write: a stopped account's list read on this computer, the
//! person's order and sub-session links kept across restarts with their event, the latest link
//! counting over what a window remembers, deleting forgetting links and what waited for the
//! conversation, the list Linux gave kept while sync is off, conversations that ran headless
//! flagged until taken up interactively, and refusals. How transcripts are read and placed is
//! tested in `src/conversations/index/` and `cm-conversations`; the helper that lists Linux's
//! own conversations in `cm-instance`'s `conversation_list`.
#![cfg(all(feature = "fake", unix))]
#![allow(clippy::unwrap_used)]

mod common;

use std::path::{Path, PathBuf};

use cm_daemon::{Endpoints, Options, RuntimeChoice};
use cm_model::InstanceId;
use cm_proto::chat::ChatListQuery;
use cm_proto::{
    ArrangeProjects, ConversationIndex, ConversationIndexSource, ConversationStart,
    DeleteConversation, DeleteInstance, ErrorCode, Event, FillInLinks, IndexedConversation,
    InstancePatch, InstanceTarget, KeptLink, LinkConversation, StartInstance, UpdateInstance,
    method,
};
use common::{TestDaemon, canonical, fast_timing, next_event, project_dir, ready_instance, share};
use tempfile::TempDir;

const FIRST: &str = "0b7c6f2e-8d1a-4c3b-9e5f-1a2b3c4d5e6f";
const SECOND: &str = "1c8d7a3f-9e2b-4d4c-8f60-2b3c4d5e6f70";
const THIRD: &str = "2d9e8b40-af3c-4e5d-9071-3c4d5e6f7081";
const ELSEWHERE: &str = "3eaf9c51-b04d-4f6e-8182-4d5e6f708192";

/// A daemon whose home folder, and so whose conversation library, is in `dir`.
async fn start(dir: TempDir) -> TestDaemon {
    let shortcuts = common::test_shortcuts(dir.path(), "/bin/zsh");
    let home = shortcuts.home.clone();
    TestDaemon::launch_with(dir, move |paths, secrets, open_app| Options {
        paths: paths.clone(),
        runtime: RuntimeChoice::Fake,
        secrets,
        home,
        timing: fast_timing(),
        shortcuts,
        endpoints: Endpoints::unchecked(),
        open_app,
    })
    .await
}

fn library(daemon: &TestDaemon) -> PathBuf {
    daemon.home().join(".claude").join("projects")
}

/// A record of one message in `cwd`, written by Claude Code run as `entrypoint` says.
fn message(cwd: &str, text: &str, entrypoint: Option<&str>) -> String {
    let mut record = serde_json::json!({
        "type": "user",
        "cwd": cwd,
        "timestamp": "2026-11-17T08:00:00.000Z",
        "message": {"role": "user", "content": text}
    });
    if let Some(entrypoint) = entrypoint {
        record["entrypoint"] = entrypoint.into();
    }
    format!("{record}\n")
}

/// A transcript of one message started in `cwd`, with Claude Code's title when given.
fn transcript(path: &Path, cwd: &str, text: &str, title: Option<&str>) {
    ran(path, cwd, text, title, None);
}

/// [`transcript`], written by Claude Code run as `entrypoint` says.
fn ran(path: &Path, cwd: &str, text: &str, title: Option<&str>, entrypoint: Option<&str>) {
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    let mut lines = message(cwd, text, entrypoint);
    if let Some(title) = title {
        lines.push_str(&format!(
            "{}\n",
            serde_json::json!({"type": "ai-title", "aiTitle": title})
        ));
    }
    std::fs::write(path, lines).unwrap();
}

fn target(instance: &str) -> InstanceTarget {
    InstanceTarget {
        instance: instance.into(),
    }
}

fn conversation<'a>(index: &'a ConversationIndex, session: &str) -> &'a IndexedConversation {
    index
        .conversations
        .iter()
        .find(|conversation| conversation.session == session)
        .unwrap_or_else(|| panic!("{session} is not listed"))
}

async fn sync(client: &cm_client::Client, id: InstanceId, is_on: bool) {
    client
        .call::<method::InstanceUpdate>(UpdateInstance {
            id,
            patch: InstancePatch {
                sync_host_sessions: Some(is_on),
                ..InstancePatch::default()
            },
        })
        .await
        .unwrap();
}

/// An account "Work" with conversation sync on and a shared folder whose conversations are in
/// the library, a worktree's among them (which another account "Home" started headless, as a
/// delegated task); one in the account's own folder; and one of a folder it was not given.
struct Fixture {
    daemon: TestDaemon,
    work: InstanceId,
    home: InstanceId,
    project: String,
    _project: TempDir,
}

async fn fixture() -> Fixture {
    let daemon = start(TempDir::new().unwrap()).await;
    let client = daemon.client().await;
    let work = ready_instance(&client, "Work").await.instance.id;
    let home = ready_instance(&client, "Home").await.instance.id;
    sync(&client, work, true).await;
    let folder = project_dir();
    share(&client, folder.path(), work).await;
    let project = canonical(folder.path()).to_str().unwrap().to_owned();
    let worktree = format!("{project}/.claude/worktrees/fix-login");
    let key = cm_conversations::project_key;
    let library = library(&daemon);
    ran(
        &library.join(key(&project)).join(format!("{FIRST}.jsonl")),
        &project,
        "Fix the login",
        Some("Login fix"),
        Some("cli"),
    );
    ran(
        &library.join(key(&worktree)).join(format!("{SECOND}.jsonl")),
        &worktree,
        "[Image #1] Review the login",
        None,
        Some("sdk-cli"),
    );
    transcript(
        &daemon
            .paths
            .instance_dir(work)
            .join("conversations/-home-zoe-notes")
            .join(format!("{THIRD}.jsonl")),
        "/home/zoe/notes",
        "Plan the week",
        None,
    );
    transcript(
        &library
            .join(key("/Users/somebody/else"))
            .join(format!("{ELSEWHERE}.jsonl")),
        "/Users/somebody/else",
        "Not shared",
        None,
    );
    let origin = cm_conversations::Origin {
        session: SECOND.into(),
        project: key(&worktree),
        account: home.to_string(),
        at: 1,
    };
    let log = daemon
        .paths
        .instance_dir(home)
        .join("conversation-origins.jsonl");
    std::fs::write(log, origin.line()).unwrap();
    Fixture {
        daemon,
        work,
        home,
        project,
        _project: folder,
    }
}

#[tokio::test]
async fn a_stopped_account_s_list_is_read_on_this_computer() {
    let Fixture {
        daemon,
        work,
        home,
        project,
        _project,
    } = fixture().await;
    let client = daemon.client().await;
    let index = client
        .call::<method::ConversationsIndex>(target("Work"))
        .await
        .unwrap();
    assert_eq!(index.instance, work);
    assert_eq!(index.source, ConversationIndexSource::Live);
    assert!(!index.is_partial);
    assert!(!index.is_arranged);
    assert_eq!(index.conversations.len(), 3, "{:#?}", index.conversations);

    let first = conversation(&index, FIRST);
    assert_eq!(first.project, project);
    assert_eq!(first.title.as_deref(), Some("Login fix"));
    assert_eq!(first.prompt.as_deref(), Some("Fix the login"));
    assert_eq!(first.origin, Some(ConversationStart::Computer));
    assert!(!first.is_open, "a stopped account has nothing open");
    assert!(!first.is_headless);
    let second = conversation(&index, SECOND);
    assert_eq!(second.project, project);
    assert_eq!(second.worktree.as_deref(), Some("fix-login"));
    assert_eq!(
        second.origin,
        Some(ConversationStart::Account { instance: home })
    );
    assert!(second.is_headless);
    let third = conversation(&index, THIRD);
    assert_eq!(third.project, "/home/zoe/notes");
    assert_eq!(third.origin, None);
    assert!(!third.is_headless, "nothing says how it ran");

    let mut projects: Vec<(&str, bool, u32)> = index
        .projects
        .iter()
        .map(|found| {
            (
                found.path.as_str(),
                found.is_linux_only,
                found.conversations,
            )
        })
        .collect();
    projects.sort_unstable();
    let mut expected = vec![(project.as_str(), false, 2), ("/home/zoe/notes", true, 1)];
    expected.sort_unstable();
    assert_eq!(projects, expected);

    // Another account sees none of them: it was given no folder, and has none of its own.
    sync(&client, home, true).await;
    let other = client
        .call::<method::ConversationsIndex>(target("Home"))
        .await
        .unwrap();
    assert!(other.conversations.is_empty());
    daemon.stop().await;
}

#[tokio::test]
async fn the_person_s_order_is_kept_and_told() {
    let Fixture {
        daemon,
        work,
        project,
        _project,
        ..
    } = fixture().await;
    let client = daemon.client().await;
    let events_client = daemon.client().await;
    let mut events = events_client.subscribe(None).await.unwrap();
    let order = vec!["/home/zoe/notes".to_owned(), project.clone()];
    client
        .call::<method::ConversationsArrangeProjects>(ArrangeProjects {
            instance: "Work".into(),
            projects: order.clone(),
        })
        .await
        .unwrap();
    let told = next_event(&mut events, |event| {
        matches!(event, Event::ConversationIndexChanged(changed) if changed.instance == work)
    })
    .await;
    assert!(matches!(told, Event::ConversationIndexChanged(_)));
    let arranged = |index: &ConversationIndex| -> Vec<String> {
        index
            .projects
            .iter()
            .map(|found| found.path.clone())
            .collect()
    };
    let index = client
        .call::<method::ConversationsIndex>(target("Work"))
        .await
        .unwrap();
    assert!(index.is_arranged);
    assert_eq!(arranged(&index), order);

    drop(events);
    drop(client);
    drop(events_client);
    let dir = daemon.stop().await;
    let daemon = start(dir).await;
    let client = daemon.client().await;
    let index = client
        .call::<method::ConversationsIndex>(target("Work"))
        .await
        .unwrap();
    assert!(index.is_arranged, "kept across a restart");
    assert_eq!(arranged(&index), order);

    for (projects, why) in [
        (vec!["/a".to_owned(), "/a".to_owned()], "duplicate"),
        (vec![String::new()], "invalid"),
        (vec!["/a\n".to_owned()], "invalid"),
        (vec!["/".repeat(cm_proto::MAX_PROJECT_PATH + 1)], "tooLong"),
        (
            (0..=cm_proto::MAX_ARRANGED_PROJECTS)
                .map(|n| format!("/{n}"))
                .collect(),
            "tooMany",
        ),
    ] {
        let refused = client
            .call::<method::ConversationsArrangeProjects>(ArrangeProjects {
                instance: "Work".into(),
                projects,
            })
            .await
            .unwrap_err();
        assert_eq!(refused.code, ErrorCode::InvalidRequest, "{why}");
        assert_eq!(refused.param("projects"), Some(why));
    }
    // An empty order goes back to the order of their latest activity.
    client
        .call::<method::ConversationsArrangeProjects>(ArrangeProjects {
            instance: "Work".into(),
            projects: Vec::new(),
        })
        .await
        .unwrap();
    let index = client
        .call::<method::ConversationsIndex>(target("Work"))
        .await
        .unwrap();
    assert!(!index.is_arranged);
    daemon.stop().await;
}

#[tokio::test]
async fn sub_sessions_are_linked_and_deleting_forgets_their_links() {
    let Fixture {
        daemon,
        work,
        _project,
        ..
    } = fixture().await;
    let client = daemon.client().await;
    let events_client = daemon.client().await;
    let mut events = events_client.subscribe(None).await.unwrap();
    let link = |session: &str, parent: Option<&str>, title: Option<&str>| LinkConversation {
        instance: "Work".into(),
        session: session.into(),
        parent: parent.map(str::to_owned),
        title: title.map(str::to_owned),
    };
    client
        .call::<method::ConversationsLink>(link(
            &SECOND.to_ascii_uppercase(),
            Some(FIRST),
            Some("  Review  "),
        ))
        .await
        .unwrap();
    next_event(&mut events, |event| {
        matches!(event, Event::ConversationIndexChanged(changed) if changed.instance == work)
    })
    .await;
    let index = client
        .call::<method::ConversationsIndex>(target("Work"))
        .await
        .unwrap();
    let second = conversation(&index, SECOND);
    assert_eq!(second.parent.as_deref(), Some(FIRST));
    assert_eq!(second.given_title.as_deref(), Some("Review"));

    for (bad, param, why) in [
        (link(FIRST, Some(FIRST), None), "parent", "same"),
        (link("../x", Some(FIRST), None), "session", "invalid"),
        (link(FIRST, Some("x"), None), "parent", "invalid"),
        (link(FIRST, Some(SECOND), Some("a\nb")), "title", "invalid"),
    ] {
        let refused = client
            .call::<method::ConversationsLink>(bad)
            .await
            .unwrap_err();
        assert_eq!(refused.code, ErrorCode::InvalidRequest);
        assert_eq!(refused.param(param), Some(why));
    }
    let refused = client
        .call::<method::ConversationsIndex>(target("Nobody"))
        .await
        .unwrap_err();
    assert_eq!(refused.code, ErrorCode::NotFound);

    // Deleting the parent forgets the link, though the simulated account had no files.
    client
        .call::<method::InstanceStart>(StartInstance {
            instance: "Work".into(),
            wait: true,
        })
        .await
        .unwrap();
    client
        .call::<method::ConversationsDelete>(DeleteConversation {
            instance: "Work".into(),
            session: FIRST.into(),
            stop: false,
        })
        .await
        .unwrap();
    next_event(&mut events, |event| {
        matches!(event, Event::ConversationIndexChanged(changed) if changed.instance == work)
    })
    .await;
    let index = client
        .call::<method::ConversationsIndex>(target("Work"))
        .await
        .unwrap();
    assert_eq!(conversation(&index, SECOND).parent, None);

    // Forgetting a link that is not there changes nothing.
    client
        .call::<method::ConversationsLink>(link(SECOND, None, None))
        .await
        .unwrap();
    daemon.stop().await;
}

/// A link is the latest word on whose sub-session a conversation is, its title stays until
/// another is given, and what a window remembers counts only where nobody ever said.
#[tokio::test]
async fn the_latest_link_counts_and_what_a_window_remembers_only_fills_in() {
    let Fixture {
        daemon, _project, ..
    } = fixture().await;
    let client = daemon.client().await;
    let link = async |session: &str, parent: Option<&str>, title: Option<&str>| {
        client
            .call::<method::ConversationsLink>(LinkConversation {
                instance: "Work".into(),
                session: session.into(),
                parent: parent.map(str::to_owned),
                title: title.map(str::to_owned),
            })
            .await
    };
    let fill_in = async |links: Vec<(&str, &str, Option<&str>)>| {
        let kept = |(session, parent, title): (&str, &str, Option<&str>)| KeptLink {
            session: session.into(),
            parent: parent.into(),
            title: title.map(str::to_owned),
        };
        client
            .call::<method::ConversationsFillInLinks>(FillInLinks {
                instance: "Work".into(),
                links: links.into_iter().map(kept).collect(),
            })
            .await
    };
    let of_second = async || {
        let index = client
            .call::<method::ConversationsIndex>(target("Work"))
            .await
            .unwrap();
        let second = conversation(&index, SECOND);
        (second.parent.clone(), second.given_title.clone())
    };
    let is = |parent: Option<&str>, title: Option<&str>| {
        (parent.map(str::to_owned), title.map(str::to_owned))
    };

    // One that is not well formed keeps none of the others out.
    let links = vec![("../x", FIRST, None), (SECOND, FIRST, Some("Review"))];
    fill_in(links).await.unwrap();
    assert_eq!(of_second().await, is(Some(FIRST), Some("Review")));
    link(SECOND, Some(THIRD), None).await.unwrap();
    assert_eq!(of_second().await, is(Some(THIRD), Some("Review")));
    fill_in(vec![(SECOND, FIRST, Some("As it was"))])
        .await
        .unwrap();
    assert_eq!(of_second().await, is(Some(THIRD), Some("Review")));

    // No conversation is under one that is under it.
    let refused = link(THIRD, Some(SECOND), None).await.unwrap_err();
    assert_eq!(refused.code, ErrorCode::InvalidRequest);
    assert_eq!(refused.param("parent"), Some("loop"));
    fill_in(vec![(THIRD, SECOND, None)]).await.unwrap();

    link(SECOND, None, None).await.unwrap();
    assert_eq!(of_second().await, is(None, None));
    fill_in(vec![(SECOND, FIRST, Some("Review"))])
        .await
        .unwrap();
    assert_eq!(of_second().await, is(None, None), "it was taken out");

    let many = vec![(SECOND, FIRST, None); cm_proto::MAX_FILLED_IN_LINKS + 1];
    let refused = fill_in(many).await.unwrap_err();
    assert_eq!(refused.param("links"), Some("tooMany"));
    daemon.stop().await;
}

/// Two accounts share the folder, and only one was told whose sub-session a conversation is: the
/// other goes by that, as far as it can see the two, until it is told itself.
#[tokio::test]
async fn an_account_never_told_goes_by_what_another_with_the_same_folder_was() {
    let Fixture {
        daemon,
        home,
        _project,
        ..
    } = fixture().await;
    let client = daemon.client().await;
    sync(&client, home, true).await;
    share(&client, _project.path(), home).await;
    let link = async |account: &str, parent: Option<&str>| {
        let link = LinkConversation {
            instance: account.into(),
            session: SECOND.into(),
            parent: parent.map(str::to_owned),
            title: parent.map(|_| "Review".to_owned()),
        };
        let linked = client.call::<method::ConversationsLink>(link).await;
        linked.unwrap();
    };
    // By the account's list in the app, and by both kinds of the phone's.
    let seen_at_home = async || {
        let index = client.call::<method::ConversationsIndex>(target("Home"));
        let index = index.await.unwrap();
        let of_second = conversation(&index, SECOND).clone();
        let mut told = vec![serde_json::to_string(&index).unwrap()];
        for instance in [None, Some(home.as_uuid().into())] {
            let query = ChatListQuery {
                instance,
                ..ChatListQuery::default()
            };
            let mut recent = client.call::<method::ChatList>(query).await.unwrap().recent;
            recent.retain(|entry| entry.chat.instance.as_uuid() == home.as_uuid());
            let entry = recent.iter().find(|entry| entry.chat.session == SECOND);
            assert_eq!(entry.unwrap().parent, of_second.parent);
            told.push(serde_json::to_string(&recent).unwrap());
        }
        let title = of_second.given_title.as_deref();
        assert_eq!(title, of_second.parent.as_ref().map(|_| "Review"));
        // Not even the id of what only the other account has.
        assert!(told.iter().all(|told| !told.contains(THIRD)));
        of_second.parent
    };
    let under_first = Some(FIRST.to_owned());

    assert_eq!(seen_at_home().await, None);
    link("Work", Some(FIRST)).await;
    assert_eq!(seen_at_home().await, under_first);
    link("Work", Some(THIRD)).await;
    assert_eq!(seen_at_home().await, None, "it can't see that one");
    let remembered = FillInLinks {
        instance: "Home".into(),
        links: vec![KeptLink {
            session: SECOND.into(),
            parent: FIRST.into(),
            title: Some("Review".into()),
        }],
    };
    let filled_in = client.call::<method::ConversationsFillInLinks>(remembered);
    filled_in.await.unwrap();
    assert_eq!(seen_at_home().await, None, "nor does a memory count");
    link("Work", Some(FIRST)).await;
    assert_eq!(seen_at_home().await, under_first);

    link("Home", None).await;
    link("Work", Some(THIRD)).await;
    link("Work", Some(FIRST)).await;
    assert_eq!(seen_at_home().await, None, "its own word counts first");
    link("Home", Some(FIRST)).await;
    link("Work", None).await;
    assert_eq!(seen_at_home().await, under_first);
    daemon.stop().await;
}

/// The one that was told is deleted. The other goes on by what it said, of what it can see too:
/// what the deleted one alone had is gone with it, and what waits for a conversation the other
/// has a record of stays.
#[tokio::test]
async fn what_a_deleted_account_said_is_left_to_those_that_go_by_it() {
    let Fixture {
        daemon,
        work,
        home,
        _project,
        ..
    } = fixture().await;
    let client = daemon.client().await;
    sync(&client, home, true).await;
    share(&client, _project.path(), home).await;
    let links = [
        (SECOND, FIRST, "Review"),
        (FIRST, THIRD, "Login"),
        (THIRD, ELSEWHERE, "Only there"),
    ];
    for (session, parent, title) in links {
        let link = LinkConversation {
            instance: "Work".into(),
            session: session.into(),
            parent: Some(parent.into()),
            title: Some(title.into()),
        };
        let linked = client.call::<method::ConversationsLink>(link).await;
        linked.unwrap();
    }
    let kept = daemon.paths.data_dir().join("sub_sessions");
    std::fs::create_dir_all(&kept).unwrap();
    let waits = [SECOND, THIRD].map(|session| kept.join(format!("{session}.json")));
    for waits in &waits {
        std::fs::write(waits, "{}").unwrap();
    }

    let delete = DeleteInstance {
        id: work,
        confirm: "claude1".into(),
        delete_proxy: false,
    };
    let deleted = client.call::<method::InstanceDelete>(delete).await;
    deleted.unwrap();
    assert_eq!(waits.map(|waits| waits.exists()), [true, false]);
    let database = daemon.paths.state_db();
    let dir = daemon.stop().await;
    let database = rusqlite::Connection::open(database).unwrap();
    let kept: i64 = database
        .query_row(
            "SELECT count(*) FROM conversation_links \
             WHERE session_id = ?1 OR parent_id = ?1 OR title = 'Only there'",
            [THIRD],
            |row| row.get(0),
        )
        .unwrap();
    assert_eq!(kept, 0, "nothing of what the other never saw");
    drop(database);

    let daemon = start(dir).await;
    let client = daemon.client().await;
    let index = client.call::<method::ConversationsIndex>(target("Home"));
    let index = index.await.unwrap();
    let second = conversation(&index, SECOND);
    assert_eq!(second.parent.as_deref(), Some(FIRST));
    assert_eq!(second.given_title.as_deref(), Some("Review"));
    assert_eq!(conversation(&index, FIRST).parent, None);
    daemon.stop().await;
}

/// A link closes a circle where the account's list shows one, by whosever word, and nowhere else.
#[tokio::test]
async fn a_circle_is_one_the_list_shows() {
    let Fixture {
        daemon,
        home,
        _project,
        ..
    } = fixture().await;
    let client = daemon.client().await;
    sync(&client, home, true).await;
    share(&client, _project.path(), home).await;
    let link = async |account: &str, session: &str, parent: Option<&str>| {
        let link = LinkConversation {
            instance: account.into(),
            session: session.into(),
            parent: parent.map(str::to_owned),
            title: None,
        };
        client.call::<method::ConversationsLink>(link).await
    };
    link("Work", SECOND, Some(FIRST)).await.unwrap();
    let refused = link("Home", FIRST, Some(SECOND)).await.unwrap_err();
    assert_eq!(refused.param("parent"), Some("loop"));

    link("Work", SECOND, None).await.unwrap();
    link("Home", FIRST, Some(SECOND)).await.unwrap();
    daemon.stop().await;
}

/// Earlier versions put conversations under each other in a circle where they were asked to: of
/// one the oldest link goes as the daemon starts.
#[tokio::test]
async fn a_circle_an_earlier_version_left_is_undone_as_the_daemon_starts() {
    let Fixture {
        daemon,
        work,
        _project,
        ..
    } = fixture().await;
    let database = daemon.paths.state_db();
    let dir = daemon.stop().await;
    let database = rusqlite::Connection::open(database).unwrap();
    for (session, parent, at) in [(FIRST, SECOND, 1), (SECOND, THIRD, 2), (THIRD, FIRST, 3)] {
        let link = "INSERT INTO conversation_links (instance_id, session_id, parent_id, linked_at) \
                    VALUES (?1, ?2, ?3, ?4)";
        let link = database.execute(link, (work.to_string(), session, parent, at));
        assert_eq!(link.unwrap(), 1);
    }
    drop(database);

    let daemon = start(dir).await;
    let client = daemon.client().await;
    let index = client
        .call::<method::ConversationsIndex>(target("Work"))
        .await
        .unwrap();
    let parent = |session: &str| conversation(&index, session).parent.as_deref();
    assert_eq!(parent(FIRST), None);
    assert_eq!(parent(SECOND), Some(THIRD));
    assert_eq!(parent(THIRD), Some(FIRST));
    daemon.stop().await;
}

/// What waits for a conversation is kept by its session alone. Another account's copy may be the
/// one it is for: it goes with the last of them.
#[tokio::test]
async fn what_waits_for_a_conversation_goes_with_the_last_copy_of_it() {
    let Fixture {
        daemon,
        project,
        _project,
        ..
    } = fixture().await;
    let client = daemon.client().await;
    let worktree = cm_conversations::project_key(&format!("{project}/.claude/worktrees/fix-login"));
    let record = library(&daemon).join(worktree);
    let record = record.join(format!("{SECOND}.jsonl"));
    let kept = daemon.paths.data_dir().join("sub_sessions");
    std::fs::create_dir_all(&kept).unwrap();
    let waits = kept.join(format!("{SECOND}.json"));
    std::fs::write(&waits, "{}").unwrap();
    for account in ["Work", "Home"] {
        client
            .call::<method::ConversationsLink>(LinkConversation {
                instance: account.into(),
                session: SECOND.into(),
                parent: Some(FIRST.into()),
                title: None,
            })
            .await
            .unwrap();
        client
            .call::<method::InstanceStart>(StartInstance {
                instance: account.into(),
                wait: true,
            })
            .await
            .unwrap();
    }
    for (account, is_left) in [("Work", true), ("Home", false)] {
        client
            .call::<method::ConversationsDelete>(DeleteConversation {
                instance: account.into(),
                session: SECOND.into(),
                stop: false,
            })
            .await
            .unwrap();
        assert_eq!(waits.exists(), is_left, "deleted in {account}");
        if is_left {
            // The simulated Linux leaves this computer's records alone.
            std::fs::remove_file(&record).unwrap();
        }
    }
    daemon.stop().await;
}

#[tokio::test]
async fn with_sync_off_the_list_linux_gave_is_kept() {
    let daemon = start(TempDir::new().unwrap()).await;
    let client = daemon.client().await;
    let work = ready_instance(&client, "Work").await.instance.id;
    sync(&client, work, false).await;
    let index = client
        .call::<method::ConversationsIndex>(target("Work"))
        .await
        .unwrap();
    assert_eq!(index.source, ConversationIndexSource::Unknown);
    assert!(index.conversations.is_empty() && index.projects.is_empty());

    client
        .call::<method::InstanceStart>(StartInstance {
            instance: "Work".into(),
            wait: true,
        })
        .await
        .unwrap();
    // The simulated Linux keeps no conversations.
    let live = client
        .call::<method::ConversationsIndex>(target("Work"))
        .await
        .unwrap();
    assert_eq!(live.source, ConversationIndexSource::Live);
    assert!(live.conversations.is_empty());
    let saved = daemon
        .paths
        .instance_dir(work)
        .join("conversation-index.json");
    common::eventually(|| async { saved.exists() }).await;

    // A restart stops the account.
    let dir = daemon.stop().await;
    let daemon = start(dir).await;
    let client = daemon.client().await;
    let kept = client
        .call::<method::ConversationsIndex>(target("Work"))
        .await
        .unwrap();
    assert_eq!(kept.source, ConversationIndexSource::Saved);
    assert_eq!(kept.read_at, live.read_at);
    daemon.stop().await;
}

#[tokio::test]
async fn a_list_someone_looks_at_tells_when_a_conversation_comes() {
    let Fixture {
        daemon,
        work,
        project,
        _project,
        ..
    } = fixture().await;
    let client = daemon.client().await;
    let events_client = daemon.client().await;
    let mut events = events_client.subscribe(None).await.unwrap();
    let before = client
        .call::<method::ConversationsIndex>(target("Work"))
        .await
        .unwrap();
    assert_eq!(before.conversations.len(), 3);
    let added = "4fb0ad62-c15e-4a7f-9293-5e6f708192a3";
    transcript(
        &library(&daemon)
            .join(cm_conversations::project_key(&project))
            .join(format!("{added}.jsonl")),
        &project,
        "Something new",
        None,
    );
    next_event(&mut events, |event| {
        matches!(event, Event::ConversationIndexChanged(changed) if changed.instance == work)
    })
    .await;
    let after = client
        .call::<method::ConversationsIndex>(target("Work"))
        .await
        .unwrap();
    assert_eq!(
        conversation(&after, added).prompt.as_deref(),
        Some("Something new")
    );
    assert!(conversation(&after, SECOND).is_headless);

    // The delegated task is taken up at a terminal: it is headless no more, and that is told.
    let worktree = format!("{project}/.claude/worktrees/fix-login");
    let path = library(&daemon)
        .join(cm_conversations::project_key(&worktree))
        .join(format!("{SECOND}.jsonl"));
    let mut file = std::fs::File::options().append(true).open(path).unwrap();
    std::io::Write::write_all(
        &mut file,
        message(&worktree, "Go on", Some("cli")).as_bytes(),
    )
    .unwrap();
    drop(file);
    next_event(&mut events, |event| {
        matches!(event, Event::ConversationIndexChanged(changed) if changed.instance == work)
    })
    .await;
    let resumed = client
        .call::<method::ConversationsIndex>(target("Work"))
        .await
        .unwrap();
    assert!(!conversation(&resumed, SECOND).is_headless);
    daemon.stop().await;
}
