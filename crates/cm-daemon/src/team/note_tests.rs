use super::*;

#[test]
fn notes_follow_the_language_and_keep_their_details() {
    let paused = Note::Paused {
        step: Some("Bash cargo test".into()),
        host_jobs: vec!["npm run dev".into()],
    };
    let english = paused.text(Language::En);
    assert!(english.starts_with("Paused before \"Bash cargo test\" finished"));
    assert!(english.ends_with("stopped with it: npm run dev."));
    let chinese = paused.text(Language::ZhTw);
    assert!(
        chinese.starts_with("在「Bash cargo test」完成前暫停"),
        "{chinese}"
    );
    assert!(chinese.contains("npm run dev"));
    assert_eq!(
        Note::TimedOut { minutes: 1 }.text(Language::En),
        "It ran longer than its limit of 1 minute and was stopped. Reply to continue in the same conversation."
    );
}

#[test]
fn notes_read_in_simplified_chinese_and_japanese_with_their_details() {
    let paused = Note::Paused {
        step: Some("Bash cargo test".into()),
        host_jobs: vec!["npm run dev".into(), "vite".into()],
    };
    let simplified = paused.text(Language::ZhCn);
    assert!(
        simplified.starts_with("在“Bash cargo test”完成前暂停"),
        "{simplified}"
    );
    assert!(simplified.ends_with("npm run dev；vite。"), "{simplified}");
    let japanese = paused.text(Language::Ja);
    assert!(japanese.starts_with("「Bash cargo test」"), "{japanese}");
    assert!(japanese.ends_with("npm run dev、vite。"), "{japanese}");
    let limit = Note::AgentUsageLimit {
        agent: "Codex".into(),
        reset: Some("7pm".into()),
    };
    for language in [Language::ZhCn, Language::Ja] {
        let text = limit.text(language);
        assert!(
            text.starts_with("Codex ") && text.contains(" 7pm "),
            "{text}"
        );
        assert!(!text.contains([',', ';', '!', '?', '(', ')']), "{text}");
    }
}

#[test]
fn failures_say_what_happened_and_what_to_do() {
    let limit = Note::UsageLimit {
        helper: "Lucky".into(),
        reset: Some("7pm (Asia/Taipei)".into()),
        window: None,
    };
    assert_eq!(
        limit.text(Language::ZhTw),
        "Lucky 的 Claude 用量已達上限，會在 7pm (Asia/Taipei) 重置。Claude Manager 會自動等它恢復，或把任務交給其他帳號。"
    );
    let weekly = Note::UsageLimit {
        helper: "Ultra".into(),
        reset: Some("Mon 9am".into()),
        window: Some(cm_proto::TeamQuotaWindow::Weekly),
    };
    assert!(
        weekly
            .text(Language::ZhTw)
            .starts_with("Ultra 的 Claude 本週額度已用完")
    );
    assert!(weekly.text(Language::En).contains("weekly usage limit"));
    assert!(
        Note::SignedOut {
            helper: "Lucky".into()
        }
        .text(Language::En)
        .contains("sign in to Claude, then try the task again")
    );
    assert!(
        Note::FolderReadOnly {
            helper: "Lucky".into()
        }
        .text(Language::En)
        .contains("Let Lucky change the folder")
    );
}

#[test]
fn fixed_sign_ins_and_folders_are_tried_again_not_handed_over_again() {
    let helper = || "Lucky".to_owned();
    for note in [
        Note::SignedOut { helper: helper() },
        Note::FolderNotShared {
            helper: helper(),
            problem: None,
        },
        Note::FolderNotShared {
            helper: helper(),
            problem: Some("another folder now sits at /repo; share it again".into()),
        },
        Note::FolderReadOnly { helper: helper() },
    ] {
        let english = note.text(Language::En);
        assert!(english.contains("try the task again"), "{english}");
        assert!(
            english.ends_with("without being handed over again."),
            "{english}"
        );
        let chinese = note.text(Language::ZhTw);
        assert!(
            chinese.ends_with("再按「再試一次」，任務會接著做，不必重新派工。"),
            "{chinese}"
        );
        let simplified = note.text(Language::ZhCn);
        assert!(simplified.contains("“再试一次”"), "{simplified}");
        let japanese = note.text(Language::Ja);
        assert!(japanese.contains("「もう一度試す」"), "{japanese}");
    }
}

#[test]
fn clients_get_what_a_note_is_about() {
    assert_eq!(
        Note::SignedOut {
            helper: "Lucky".into()
        }
        .kind(),
        TeamNoteKind::SignedOut
    );
    assert_eq!(
        Note::FolderNotShared {
            helper: "Lucky".into(),
            problem: None,
        }
        .kind(),
        TeamNoteKind::FolderNotShared
    );
    assert_eq!(
        Note::AgentUsageLimit {
            agent: "Codex".into(),
            reset: None
        }
        .kind(),
        TeamNoteKind::AgentUsageLimit
    );
    // The kind's wire name is the stored kind in snake case.
    for note in [
        Note::InvalidFolder,
        Note::GitGuardMoved,
        Note::Requeued,
        Note::TimedOut { minutes: 5 },
        Note::FolderReadOnly {
            helper: "Lucky".into(),
        },
    ] {
        let stored: serde_json::Value = serde_json::from_str(&note.stored().unwrap()).unwrap();
        let camel = stored["kind"].as_str().unwrap();
        let snake: String = camel
            .chars()
            .flat_map(|letter| {
                let lower = letter.to_ascii_lowercase();
                (letter.is_ascii_uppercase())
                    .then_some('_')
                    .into_iter()
                    .chain(std::iter::once(lower))
            })
            .collect();
        assert_eq!(serde_json::to_value(note.kind()).unwrap(), snake.as_str());
    }
}

#[test]
fn notes_are_stored_as_their_kind_and_details() {
    let note = Note::BranchTaken {
        taken: "cm/lucky/t7k2a".into(),
        used: "cm/lucky/t7k2a-2".into(),
    };
    let stored = note.stored().unwrap();
    assert_eq!(
        stored,
        r#"{"kind":"branchTaken","taken":"cm/lucky/t7k2a","used":"cm/lucky/t7k2a-2"}"#
    );
    assert_eq!(Note::from_stored(&stored), Some(note));
    assert_eq!(Note::from_stored("plain words"), None);
    assert_eq!(
        Note::from_stored(r#"{"kind":"noReport","code":"1"}"#),
        Some(Note::NoReport {
            code: "1".into(),
            reason: None
        }),
        "notes stored before reasons existed still read"
    );
}

#[test]
fn agent_notes_name_the_agent_not_claude_code() {
    let limit = Note::AgentUsageLimit {
        agent: "Codex".into(),
        reset: Some("in 2 hours".into()),
    };
    assert_eq!(
        limit.text(Language::En),
        "Codex reached its usage limit, which resets in 2 hours. Resume the task after that, or hand it to someone else."
    );
    assert!(
        Note::AgentSignedOut {
            agent: "Codex".into()
        }
        .text(Language::ZhTw)
        .starts_with("Codex 在這台電腦上沒有登入")
    );
    let stored = Note::AgentNoReport {
        agent: "Runner".into(),
        code: "3".into(),
        reason: None,
    }
    .stored()
    .unwrap();
    assert_eq!(
        stored,
        r#"{"kind":"agentNoReport","agent":"Runner","code":"3","reason":null}"#
    );
    assert!(
        !Note::PausedBeforeStart
            .text(Language::En)
            .contains("Claude Code")
    );
}

#[test]
fn a_moved_worktree_link_points_at_the_git_guard() {
    assert!(
        Note::GitGuardMoved
            .text(Language::ZhTw)
            .contains("「Git 防護」")
    );
    assert!(
        Note::GitGuardMoved
            .text(Language::En)
            .contains("Open Git guard in Shared Folders")
    );
    assert_eq!(
        Note::GitGuardMoved.stored().unwrap(),
        r#"{"kind":"gitGuardMoved"}"#
    );
}

#[test]
fn a_refused_model_promises_only_a_model_that_is_known() {
    let refused = |instead: Option<&str>, was_default: bool| Note::AgentModelRefused {
        agent: "Codex".into(),
        model: "gpt-6.1-sol".into(),
        reason: "The 'gpt-6.1-sol' model is not supported when using Codex with a ChatGPT account."
            .into(),
        instead: instead.map(str::to_owned),
        was_default,
    };
    let picked = refused(Some("gpt-5.4"), true).text(Language::En);
    assert!(
        picked.contains("Reply to the task to try again with gpt-5.4,"),
        "{picked}"
    );
    let own = refused(None, true);
    for language in [Language::En, Language::ZhTw, Language::ZhCn, Language::Ja] {
        let text = own.text(language);
        assert!(text.contains("gpt-6.1-sol"), "{text}");
        assert!(
            !text.contains("default model,")
                && !text.contains("的預設模型重試")
                && !text.contains("的默认模型重试")
                && !text.contains("の既定のモデルでやり直します"),
            "no default to promise: {text}"
        );
    }
    let english = own.text(Language::En);
    assert!(
        english.contains("its plan expired") && english.contains("under Collaborators"),
        "{english}"
    );
    assert!(
        refused(None, false)
            .text(Language::En)
            .contains("try again with Codex's default model"),
        "a model the task chose: the agent's own default is still untried"
    );
    let stored = r#"{"kind":"agentModelRefused","agent":"Codex","model":"gpt-x","reason":"no"}"#;
    assert_eq!(
        Note::from_stored(stored),
        Some(Note::AgentModelRefused {
            agent: "Codex".into(),
            model: "gpt-x".into(),
            reason: "no".into(),
            instead: None,
            was_default: false,
        }),
        "notes stored before still read"
    );
}

#[test]
fn a_quiet_run_says_how_long_where_and_that_it_was_asked_to_check() {
    let during = Note::Unresponsive {
        helper: "Lucky".into(),
        minutes: 45,
        step: Some("Bash cargo test".into()),
    };
    assert_eq!(
        during.text(Language::En),
        "Lucky showed no output for 45 minutes during \"Bash cargo test\", so Claude Manager \
         stopped the run and asked Lucky to check where things stand and continue."
    );
    assert_eq!(
        during.text(Language::ZhTw),
        "Lucky 在「Bash cargo test」這一步 45 分鐘沒有任何輸出，Claude Manager 已停止這次執行，並請它先檢查目前的狀況再繼續。"
    );
    assert!(
        during
            .text(Language::ZhCn)
            .starts_with("Lucky 在“Bash cargo test”这一步 45 分钟没有任何输出"),
        "{}",
        during.text(Language::ZhCn)
    );
    assert!(
        during
            .text(Language::Ja)
            .starts_with("Lucky は「Bash cargo test」の実行中に 45 分間出力がなかった"),
        "{}",
        during.text(Language::Ja)
    );
    // Stored before the step was kept: between steps, as those were.
    let stored = r#"{"kind":"unresponsive","helper":"Codex","minutes":20}"#;
    let old = Note::from_stored(stored).unwrap();
    assert!(
        old.text(Language::En)
            .starts_with("Codex showed no output for 20 minutes between steps"),
        "{}",
        old.text(Language::En)
    );
    assert!(
        old.text(Language::ZhTw)
            .starts_with("Codex 在步驟之間 20 分鐘沒有任何輸出"),
        "{}",
        old.text(Language::ZhTw)
    );
    let given_up = Note::NoProgress {
        helper: "Lucky".into(),
        checks: 3,
        minutes: 20,
    };
    for language in [Language::ZhTw, Language::ZhCn, Language::Ja] {
        let text = given_up.text(language);
        assert!(text.contains('3') && text.contains("20"), "{text}");
    }
    assert!(
        given_up
            .text(Language::ZhTw)
            .ends_with("再按「再試一次」或改派這個任務。")
    );
}
