//! The worktree list, removal by hand and the spares wanted, through the crew.
// The test Linux runs Mac paths.
#![cfg(unix)]

use std::path::{Path, PathBuf};
use std::sync::Arc;

use cm_proto::{
    CrewTaskState, CrewWorktreeEntry, CrewWorktreeState, RemoveCrewWorktree, UpdateCrewProject,
};
use pretty_assertions::assert_eq;
use serde_json::json;

use crate::crew::engine::{End, Input};
use crate::crew::tests::{Fixture, fixture};

const SPARE: &str = "cm-spare-0123456789ab-aaaaaaaaaaaa";

fn make(fixture: &Fixture, name: &str) -> PathBuf {
    let path = fixture.repo.join(".claude/worktrees").join(name);
    std::fs::create_dir_all(&path).unwrap();
    path
}

/// Puts the task's worktree where a real one would be.
async fn works_at(fixture: &Fixture, task: &str) -> PathBuf {
    let path = make(fixture, &format!("cm-front-{task}"));
    let recorded = path.display().to_string();
    fixture
        .crew
        .edit(task, |found| found.worktree = Some(recorded));
    fixture.crew.keep(task).await;
    path
}

async fn list(fixture: &Fixture) -> Vec<CrewWorktreeEntry> {
    fixture
        .crew
        .worktrees(&fixture.project)
        .await
        .unwrap()
        .items
}

fn of<'a>(items: &'a [CrewWorktreeEntry], path: &Path) -> &'a CrewWorktreeEntry {
    let shown = path.display().to_string();
    items
        .iter()
        .find(|item| item.path == shown)
        .unwrap_or_else(|| panic!("{shown} is not in {items:?}"))
}

/// Removes it, or why not.
async fn remove(fixture: &Fixture, path: &Path, unmerged: bool) -> Result<(), String> {
    let params = RemoveCrewWorktree {
        project: fixture.project.clone(),
        path: path.display().to_string(),
        unmerged,
    };
    match fixture.crew.remove_worktree(params).await {
        Ok(_) => Ok(()),
        Err(error) => Err(error.param("reason").unwrap_or(&error.message).to_owned()),
    }
}

#[tokio::test]
async fn each_worktree_says_what_it_is_and_none_in_use_is_removed() {
    let fixture = fixture().await;
    let (task, mut run) = fixture.playing("Front").await;
    let own = works_at(&fixture, &task).await;
    let spare = make(&fixture, SPARE);
    let stray = make(&fixture, "cm-stray-t9999");
    make(&fixture, "theirs");

    let items = list(&fixture).await;
    assert_eq!(items.len(), 3, "{items:?}");
    let item = of(&items, &own);
    assert_eq!(
        (item.state, item.task.as_deref()),
        (CrewWorktreeState::Active, Some(task.as_str()))
    );
    assert_eq!(of(&items, &spare).state, CrewWorktreeState::Spare);
    assert_eq!(of(&items, &stray).state, CrewWorktreeState::Unknown);

    assert_eq!(remove(&fixture, &own, true).await, Err("active".into()));
    assert_eq!(
        remove(&fixture, &stray, false).await,
        Err("unmerged".into())
    );
    assert_eq!(remove(&fixture, &stray, true).await, Ok(()));
    assert_eq!(remove(&fixture, &spare, false).await, Ok(()));
    let elsewhere = remove(&fixture, &fixture.repo, true).await.unwrap_err();
    assert!(elsewhere.contains("was not found"), "{elsewhere}");

    // Done, not merged.
    fixture
        .member(
            &task,
            "report",
            json!({"outcome": "succeeded", "summary": "x"}),
        )
        .await
        .unwrap();
    run.turn_ended("bye").await;
    fixture.until(&task, CrewTaskState::Done).await;
    assert_eq!(
        of(&list(&fixture).await, &own).state,
        CrewWorktreeState::Done
    );
    assert_eq!(remove(&fixture, &own, false).await, Err("unmerged".into()));
    let crew = Arc::clone(&fixture.crew);
    let params = RemoveCrewWorktree {
        project: fixture.project.clone(),
        path: own.display().to_string(),
        unmerged: true,
    };
    let removing = tokio::spawn(async move { crew.remove_worktree(params).await });
    assert!(matches!(run.heard().await, Input::Stop));
    run.end(End::Stopped);
    removing.await.unwrap().unwrap();
    assert_eq!(fixture.view(&task).await.worktree, None);
}

#[tokio::test]
async fn spares_follow_what_the_project_asks() {
    let fixture = fixture().await;
    let (_task, _run) = fixture.playing("Front").await;
    let asked = || fixture.places.trees.spares.lock().unwrap().clone();
    let wants = |count| {
        let fixture = &fixture;
        async move {
            fixture
                .crew
                .update_project(UpdateCrewProject {
                    project: fixture.project.clone(),
                    spare_worktrees: Some(count),
                    ..UpdateCrewProject::default()
                })
                .await
                .unwrap();
        }
    };
    let repository = fixture.repo.display().to_string();

    fixture.crew.keep_spares_up().await;
    assert_eq!(asked(), Vec::new(), "none wanted, none there");
    wants(2).await;
    fixture.crew.keep_spares_up().await;
    assert_eq!(asked(), vec![(repository.clone(), 2)]);
    assert_eq!(fixture.crew.spare_goals(&fixture.project).len(), 1);

    wants(0).await;
    make(&fixture, SPARE);
    fixture.crew.keep_spares_up().await;
    assert_eq!(asked().last(), Some(&(repository, 0)), "those there go");
}
