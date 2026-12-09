use super::*;

#[tokio::test]
async fn a_worktree_starts_only_in_a_repository_and_opens_one_it_holds() {
    let folder = tempfile::tempdir().unwrap();
    let repository = folder.path().join("app");
    let inside = repository.join("web");
    std::fs::create_dir_all(&inside).unwrap();
    let named = |name: &str, base| NewWorktree {
        name: Some(name.to_owned()),
        base,
    };
    let outside = launch_in(inside.to_str().unwrap(), named("fix", None)).await;
    assert_eq!(
        outside,
        Err(ApiError::Unsupported {
            what: "worktree".to_owned()
        })
    );
    std::fs::create_dir(repository.join(".git")).unwrap();
    std::fs::create_dir_all(repository.join(".claude/worktrees/kept")).unwrap();
    let new = launch_in(
        inside.to_str().unwrap(),
        named("fix", Some(WorktreeBase::Head)),
    )
    .await
    .unwrap();
    assert!(!new.is_existing && new.sets_base);
    let kept = launch_in(
        inside.to_str().unwrap(),
        named("kept", Some(WorktreeBase::Head)),
    )
    .await
    .unwrap();
    assert!(
        kept.is_existing && !kept.sets_base,
        "one there keeps its base"
    );
    let unnamed = launch_in(inside.to_str().unwrap(), NewWorktree::default())
        .await
        .unwrap();
    assert_eq!(unnamed.name, None);
    assert!(!unnamed.sets_base, "Claude Code's own base");
}

#[test]
fn a_worktree_goes_by_an_id_that_says_nothing_of_its_path() {
    let id = worktree_id("/Users/me/app/.claude/worktrees/fix-login");
    assert_eq!(id.len(), 32);
    assert!(cm_chat_proto::limits::is_valid_key(&id));
    assert!(id.chars().all(|c| c.is_ascii_hexdigit()));
    assert_ne!(
        id,
        worktree_id("/Users/me/app/.claude/worktrees/fix-logout")
    );
    assert_eq!(id, worktree_id("/Users/me/app/.claude/worktrees/fix-login"));
}

#[test]
fn a_removal_the_bridge_refused_reads_as_the_phone_handles_it() {
    let status = WorktreeStatus {
        id: "w".to_owned(),
        name: "fix".to_owned(),
        branch: None,
        changed_files: 2,
        added: 0,
        removed: 0,
        ahead: 1,
        merge: WorktreeMerge::Unmerged,
        is_in_use: false,
    };
    assert_eq!(
        refusal(RemoveReason::Dirty, Some(&status)),
        Ok(WorktreeRemoval::Unmerged {
            ahead: 1,
            changed_files: 2
        })
    );
    assert_eq!(
        refusal(RemoveReason::Busy, None),
        Err(ApiError::ChatOpen {
            place: OpenPlace::Linux,
            account: None
        })
    );
    assert_eq!(refusal(RemoveReason::Refused, None), Err(no_worktree()));
    assert_eq!(refusal(RemoveReason::Failed, None), Err(ApiError::Internal));
}
