//! Where an account's Antigravity may work without anybody asked again (`crew::consent`): the
//! person's press in the App's window says so, and nothing else does.

use std::path::Path;
use std::sync::{Arc, Mutex};

use cm_model::Provider;
use cm_proto::{
    AddCrewMember, ApiError, ApplyCrewLineup, CrewMemberTarget, CrewProject, Event, NewCrewMember,
    NewCrewProject, PluginActor, Removed, TeamActor, TeamMemberRef, UpdateCrewMember,
    UpdateCrewProject,
};
use serde_json::json;

use super::antigravity::{agy, bare};
use super::{Fixture, card, fixture, setup};
use crate::crew::asker::{Asker, asking, asking_in_window};
use crate::crew::engine::End;
use crate::crew::{Crew, Repos, Setup, window};

/// Lucky has an Antigravity that somebody signed in to, on no card yet, and tasks work in the
/// worktrees of the project's repository.
async fn with_agy() -> Fixture {
    let mut fixture = fixture().await;
    let worktrees = fixture.repo.join(".claude/worktrees");
    std::fs::create_dir_all(&worktrees).unwrap();
    fixture.places.use_folder(&worktrees);
    bare(&mut fixture).await;
    fixture
}

fn new_far(fixture: &Fixture) -> AddCrewMember {
    AddCrewMember {
        project: fixture.project.clone(),
        member: card("Far", agy(fixture), 1),
    }
}

/// The person adds 「Far」 in the App's window.
async fn person_adds(fixture: &Fixture) -> CrewProject {
    let add = window::add_member(&fixture.crew, new_far(fixture));
    asking_in_window(add).await.unwrap()
}

fn id_of(project: &CrewProject, name: &str) -> String {
    let mut members = project.members.iter();
    let member = members.find(|member| member.name == name).unwrap();
    member.id.clone()
}

/// Whether the next task of `member` tells its program that it may work in its worktree.
async fn is_told(fixture: &Fixture, member: &str) -> bool {
    let (task, run) = fixture.playing(member).await;
    let is_told = run.spec.trusts_folder;
    run.end(End::Exited {
        detail: "the test ended it".into(),
    });
    let is_over = |view: &cm_proto::CrewTask| view.state != cm_proto::CrewTaskState::Working;
    fixture.until_that(&task, is_over).await;
    is_told
}

fn may_work(fixture: &Fixture, folder: &Path) -> bool {
    let project = &fixture.project;
    fixture.crew.lets_work(project, &agy(fixture), folder)
}

/// A new daemon's crew, whose person's home folder is `home`.
async fn at_home_in(fixture: &mut Fixture, home: &Path) {
    let setup = Setup {
        home: home.to_owned(),
        ..setup(
            &fixture.root,
            &fixture.store,
            &fixture.events,
            &fixture.linux,
        )
    };
    let repos = Arc::clone(&fixture.places) as Arc<dyn Repos>;
    fixture.go_on(Crew::with_repos(setup, repos)).await;
}

#[tokio::test(start_paused = true)]
async fn one_the_person_adds_in_the_window_works_there_at_once() {
    let fixture = with_agy().await;
    person_adds(&fixture).await;
    assert!(is_told(&fixture, "Far").await);
    assert!(!is_told(&fixture, "Front").await, "nobody asks that of it");
}

/// None of these showed the sentence that says what starts with it.
#[tokio::test(start_paused = true)]
async fn one_a_phone_or_a_plugin_adds_is_not_taken_for_the_persons_word() {
    let fixture = with_agy().await;
    let add = fixture.crew.add_member(new_far(&fixture));
    let project = asking(Asker::Person, add).await.unwrap();
    assert!(!is_told(&fixture, "Far").await);
    let target = CrewMemberTarget {
        project: fixture.project.clone(),
        member: id_of(&project, "Far"),
    };
    fixture.crew.remove_member(target).await.unwrap();
    let tidy = Arc::new(PluginActor {
        id: "p-tidy".into(),
        slug: "tidy".into(),
        name: "Tidy".into(),
    });
    let add = window::add_member(&fixture.crew, new_far(&fixture));
    let project = asking(Asker::Plugin(tidy), add).await.unwrap();
    assert!(!is_told(&fixture, "Far").await);
    let target = CrewMemberTarget {
        project: fixture.project.clone(),
        member: id_of(&project, "Far"),
    };
    fixture.crew.remove_member(target).await.unwrap();
    // As with `cm`, or in the window of a version that has no word of Antigravity.
    let add = window::add_member(&fixture.crew, new_far(&fixture));
    asking(Asker::Person, add).await.unwrap();
    assert!(!is_told(&fixture, "Far").await);
}

#[tokio::test(start_paused = true)]
async fn it_holds_after_a_restart_and_a_project_of_before_has_none() {
    let mut fixture = with_agy().await;
    person_adds(&fixture).await;
    let repo = fixture.repo.clone();
    let home = fixture.root.join("home");
    at_home_in(&mut fixture, &home).await;
    assert!(may_work(&fixture, &repo));
    // As one that another version made, or another computer.
    std::fs::remove_file(fixture.root.join("crew-consents.json")).unwrap();
    at_home_in(&mut fixture, &home).await;
    assert!(!may_work(&fixture, &repo));
}

#[tokio::test(start_paused = true)]
async fn one_that_left_and_comes_back_needs_the_persons_word_again() {
    let fixture = with_agy().await;
    let repo = fixture.repo.clone();
    let project = person_adds(&fixture).await;
    assert!(may_work(&fixture, &repo));
    let target = CrewMemberTarget {
        project: fixture.project.clone(),
        member: id_of(&project, "Far"),
    };
    fixture.crew.remove_member(target).await.unwrap();
    assert!(!may_work(&fixture, &repo));
    fixture.crew.add_member(new_far(&fixture)).await.unwrap();
    assert!(!may_work(&fixture, &repo), "back without a word");
}

/// Another of its cards is left: the account still works there.
#[tokio::test(start_paused = true)]
async fn it_holds_as_long_as_one_card_of_the_account_is_there() {
    let fixture = with_agy().await;
    let project = person_adds(&fixture).await;
    let second = AddCrewMember {
        member: card("Farther", agy(&fixture), 1),
        ..new_far(&fixture)
    };
    fixture.crew.add_member(second).await.unwrap();
    let target = CrewMemberTarget {
        project: fixture.project.clone(),
        member: id_of(&project, "Far"),
    };
    fixture.crew.remove_member(target).await.unwrap();
    assert!(may_work(&fixture, &fixture.repo));
}

#[tokio::test(start_paused = true)]
async fn it_goes_with_its_account_and_with_its_project() {
    let fixture = with_agy().await;
    let account = fixture.other;
    fixture.crew.follow_names(fixture.stop.clone());
    person_adds(&fixture).await;
    let kept = || std::fs::read_to_string(fixture.root.join("crew-consents.json")).unwrap();
    assert!(kept().contains(&account.to_string()));
    fixture
        .store
        .call(move |store| store.delete_instance(account, false).map(|_| ()))
        .await
        .unwrap();
    fixture
        .events
        .publish(Event::InstanceRemoved(Removed { id: account }));
    for _ in 0..200 {
        if !kept().contains(&account.to_string()) {
            break;
        }
        tokio::time::sleep(std::time::Duration::from_millis(50)).await;
    }
    assert!(!kept().contains(&account.to_string()));

    let fixture = with_agy().await;
    person_adds(&fixture).await;
    fixture.crew.delete_project(&fixture.project).await.unwrap();
    let kept = std::fs::read_to_string(fixture.root.join("crew-consents.json")).unwrap();
    assert!(!kept.contains(&fixture.project), "{kept}");
}

#[tokio::test(start_paused = true)]
async fn a_card_that_was_refused_leaves_no_word_behind() {
    let fixture = with_agy().await;
    let add = AddCrewMember {
        member: card("Front", agy(&fixture), 1),
        ..new_far(&fixture)
    };
    let refused: Result<_, ApiError> =
        asking_in_window(window::add_member(&fixture.crew, add)).await;
    refused.expect_err("there is a 「Front」 already");
    fixture.crew.add_member(new_far(&fixture)).await.unwrap();
    assert!(!may_work(&fixture, &fixture.repo));
}

/// Its form says it where the worker is chosen; one that only gets another name says nothing.
#[tokio::test(start_paused = true)]
async fn a_card_changed_to_it_is_the_persons_word_and_a_new_name_is_not() {
    let fixture = with_agy().await;
    let project = fixture.crew.add_member(new_far(&fixture)).await.unwrap();
    let change = async |name: &str, member: NewCrewMember| {
        let update = UpdateCrewMember {
            project: fixture.project.clone(),
            id: id_of(&project, name),
            member,
        };
        let update = window::update_member(&fixture.crew, update);
        asking_in_window(update).await.unwrap();
    };
    change("Far", card("Farther", agy(&fixture), 1)).await;
    assert!(!may_work(&fixture, &fixture.repo));
    change("Front", card("Front", agy(&fixture), 1)).await;
    assert!(may_work(&fixture, &fixture.repo));
}

#[tokio::test(start_paused = true)]
async fn a_new_projects_lead_is_the_persons_word_too() {
    let fixture = with_agy().await;
    let new = NewCrewProject {
        name: Some("Site".into()),
        folders: vec![fixture.repo.display().to_string()],
        lead: Some(fixture.other),
        lead_provider: Some(Provider::Antigravity),
    };
    let made = window::create_project(&fixture.crew, new);
    let made = asking_in_window(made).await.unwrap();
    let lets = |project: &str| {
        let folder = &fixture.repo;
        fixture.crew.lets_work(project, &agy(&fixture), folder)
    };
    assert!(lets(&made.id));
    assert!(!lets(&fixture.project), "said of the new one alone");
}

/// The proposal's card says it too, and only the person's own yes counts.
#[tokio::test(start_paused = true)]
async fn a_lineup_is_the_persons_word_once_they_apply_it() {
    let fixture = with_agy().await;
    let worker = agy(&fixture).key();
    let propose = async || {
        let cards = json!([{"name": "Far", "worker": worker, "reason": "It is fast."}]);
        let proposal = json!({"intro": "One more.", "cards": cards});
        let proposed = fixture.lead("propose_lineup", proposal).await.unwrap();
        proposed["lineup"].as_str().unwrap().to_owned()
    };
    let lineup = propose().await;
    assert!(!may_work(&fixture, &fixture.repo), "nobody said yes yet");
    let applied = fixture
        .crew
        .apply_lineup(&lineup, None, TeamActor::User, None);
    applied.await.unwrap();
    assert!(!may_work(&fixture, &fixture.repo), "as a phone applies it");
    let apply = ApplyCrewLineup {
        lineup: propose().await,
        members: None,
    };
    let applied = window::apply_lineup(&fixture.crew, apply);
    asking_in_window(applied).await.unwrap();
    assert!(may_work(&fixture, &fixture.repo));
}

#[tokio::test(start_paused = true)]
async fn only_the_projects_own_folders_are_answered_for_and_never_the_home_folder() {
    let mut fixture = with_agy().await;
    person_adds(&fixture).await;
    let (root, repo) = (fixture.root.clone(), fixture.repo.clone());
    let worktree = repo.join(".claude/worktrees/cm-far-t1");
    assert!(may_work(&fixture, &worktree));
    for other in [root.clone(), root.join("other"), root.join("repo2")] {
        assert!(!may_work(&fixture, &other), "{}", other.display());
    }
    // The project's folder is the home folder, then holds it.
    for home in [repo.clone(), repo.join("me")] {
        at_home_in(&mut fixture, &home).await;
        assert!(!may_work(&fixture, &repo));
        assert!(!may_work(&fixture, &worktree));
    }
}

/// Another folder, shared with the account.
async fn another_folder(fixture: &Fixture, name: &str) -> std::path::PathBuf {
    let another = fixture.root.join(name);
    std::fs::create_dir_all(&another).unwrap();
    let (folder, accounts) = (another.clone(), [fixture.other]);
    let shared = fixture.store.call(move |store| {
        super::share(store, &folder, &accounts);
        Ok(())
    });
    shared.await.unwrap();
    another
}

fn with_folders(fixture: &Fixture, folders: &[&Path]) -> UpdateCrewProject {
    let folders = folders.iter().map(|folder| folder.display().to_string());
    UpdateCrewProject {
        project: fixture.project.clone(),
        folders: Some(folders.collect()),
        ..UpdateCrewProject::default()
    }
}

/// The sentence was about the folders the project had when the person read it.
#[tokio::test(start_paused = true)]
async fn a_folder_that_comes_later_is_not_among_those_the_person_was_told_of() {
    let fixture = with_agy().await;
    person_adds(&fixture).await;
    let repo = fixture.repo.clone();
    let later = another_folder(&fixture, "later").await;
    let changes = async |folders: &[&Path]| {
        let change = fixture.crew.update_project(with_folders(&fixture, folders));
        asking(Asker::Person, change).await.unwrap();
    };
    // As a phone does it.
    changes(&[&repo, &later]).await;
    assert!(may_work(&fixture, &repo));
    assert!(!may_work(&fixture, &later), "nobody said what starts there");
    // One that left and comes back is asked about again, as a card is.
    changes(&[&later]).await;
    changes(&[&repo, &later]).await;
    assert!(!may_work(&fixture, &repo));
}

/// The window has `folders` now, of which its settings told what starts there as `picked` were.
async fn window_sends(fixture: &Fixture, folders: &[&Path], picked: &[&Path]) {
    let change = UpdateCrewProject {
        told_of: picked.iter().map(|it| it.display().to_string()).collect(),
        ..with_folders(fixture, folders)
    };
    let change = window::update_project(&fixture.crew, change);
    asking_in_window(change).await.unwrap();
}

/// The project's settings say it by what adds a folder.
#[tokio::test(start_paused = true)]
async fn a_folder_the_person_picks_in_the_window_is_their_word_for_that_one_alone() {
    let fixture = with_agy().await;
    let repo = fixture.repo.clone();
    let picked = another_folder(&fixture, "picked").await;
    window_sends(&fixture, &[&repo, &picked], &[&picked]).await;
    assert!(!may_work(&fixture, &picked), "nobody has a card yet");
    window_sends(&fixture, &[&repo], &[]).await;
    fixture.crew.add_member(new_far(&fixture)).await.unwrap();
    // As `cm` could say it.
    let told = UpdateCrewProject {
        told_of: vec![picked.display().to_string()],
        ..with_folders(&fixture, &[&repo, &picked])
    };
    let told = window::update_project(&fixture.crew, told);
    asking(Asker::Person, told).await.unwrap();
    assert!(!may_work(&fixture, &picked), "no window told them");
    window_sends(&fixture, &[&repo], &[]).await;

    // Another comes along that nobody picked.
    let other = another_folder(&fixture, "other").await;
    window_sends(&fixture, &[&repo, &other, &picked], &[&picked]).await;
    assert!(may_work(&fixture, &picked));
    assert!(!may_work(&fixture, &other), "nobody picked that one");
    assert!(!may_work(&fixture, &repo), "a card nobody said it of");
}

/// 「復原」 puts a folder back as it was: a phone had added it, and nobody said what starts there.
#[tokio::test(start_paused = true)]
async fn a_folder_that_is_put_back_is_no_word_of_the_persons() {
    let fixture = with_agy().await;
    person_adds(&fixture).await;
    let repo = fixture.repo.clone();
    let later = another_folder(&fixture, "later").await;
    let by_phone = with_folders(&fixture, &[&repo, &later]);
    let by_phone = fixture.crew.update_project(by_phone);
    asking(Asker::Person, by_phone).await.unwrap();
    window_sends(&fixture, &[&repo], &[]).await;
    window_sends(&fixture, &[&repo, &later], &[]).await;
    assert!(may_work(&fixture, &repo));
    assert!(!may_work(&fixture, &later), "it was only put back");
}

#[derive(Clone, Default)]
struct Log(Arc<Mutex<Vec<u8>>>);

impl std::io::Write for Log {
    fn write(&mut self, bytes: &[u8]) -> std::io::Result<usize> {
        self.0.lock().unwrap().extend_from_slice(bytes);
        Ok(bytes.len())
    }

    fn flush(&mut self) -> std::io::Result<()> {
        Ok(())
    }
}

#[tokio::test(start_paused = true)]
async fn each_time_the_log_says_which_account_and_project_and_no_path() {
    let fixture = with_agy().await;
    person_adds(&fixture).await;
    let log = Log::default();
    let writer = log.clone();
    let subscriber = tracing_subscriber::fmt()
        .with_ansi(false)
        .with_writer(move || writer.clone())
        .finish();
    // Were this the only subscriber, a line that a test on another thread reaches first would
    // be taken to have no listener, from then on.
    let _second = tracing::Dispatch::new(tracing::subscriber::NoSubscriber::new());
    let _guard = tracing::subscriber::set_default(subscriber);
    for _ in 0..2 {
        assert!(may_work(&fixture, &fixture.repo));
    }
    assert!(!may_work(&fixture, &fixture.root));
    let said = String::from_utf8(log.0.lock().unwrap().clone()).unwrap();
    let lines: Vec<&str> = said.lines().collect();
    assert_eq!(lines.len(), 2, "{said}");
    for line in lines {
        assert!(line.contains(&fixture.other.to_string()), "{line}");
        assert!(line.contains(&fixture.project), "{line}");
        assert!(!line.contains(&*fixture.root.to_string_lossy()), "{line}");
    }
    let claude = TeamMemberRef::Account(fixture.other);
    let folder = &fixture.repo;
    assert!(!fixture.crew.lets_work(&fixture.project, &claude, folder));
}
