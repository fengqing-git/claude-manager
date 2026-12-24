use super::*;

fn mac() -> Rules {
    Rules::new(vec![
        Folder::new("/Users/me/work/app", "/Users/me/work/app"),
        Folder::new(
            "/Users/me/work/app/vendor/lib",
            "/Users/me/work/app/vendor/lib",
        ),
    ])
}

#[test]
fn project_keys_match_claude_code() {
    assert_eq!(project_key("/Users/me/work/app"), "-Users-me-work-app");
    assert_eq!(project_key("/a/😀"), "-a---");
    assert_eq!(project_key("C:\\Users\\me\\app"), "C--Users-me-app");
    let long = format!("/{}", "x".repeat(250));
    let key = project_key(&long);
    assert!(key.starts_with(&format!("-{}", "x".repeat(199))));
    assert_eq!(key.len(), 200 + 1 + key.rsplit('-').next().unwrap().len());
}

#[test]
fn the_folder_and_its_subfolders_come_from_the_library() {
    let rules = mac();
    assert_eq!(
        rules.route("-Users-me-work-app"),
        Route::Library {
            host_name: "-Users-me-work-app".into(),
            folder: 0
        }
    );
    assert_eq!(
        rules.route("-Users-me-work-app-src"),
        Route::Library {
            host_name: "-Users-me-work-app-src".into(),
            folder: 0
        }
    );
    assert_eq!(
        rules.route("-Users-me-work-app-vendor-lib-x"),
        Route::Library {
            host_name: "-Users-me-work-app-vendor-lib-x".into(),
            folder: 1
        },
        "the innermost shared folder wins"
    );
    for private in ["-Users-me-work-apple", "-Users-me", "-tmp-x", "memory", ""] {
        assert_eq!(rules.route(private), Route::Private, "{private}");
    }
}

#[test]
fn windows_names_are_translated_both_ways() {
    let rules = Rules::new(vec![Folder::new(
        "/mnt/cm-host/c/Users/me/app",
        "C:\\Users\\me\\app",
    )]);
    assert_eq!(
        rules.route("-mnt-cm-host-c-Users-me-app-src"),
        Route::Library {
            host_name: "C--Users-me-app-src".into(),
            folder: 0
        }
    );
    assert_eq!(
        rules.guest_name("C--Users-me-app-src"),
        Some(("-mnt-cm-host-c-Users-me-app-src".into(), 0))
    );
    assert_eq!(rules.guest_name("C--Users-me-other"), None);
    assert!(rules.belongs(0, "c:/users/ME/app/src"));
    assert!(rules.belongs(0, "/mnt/cm-host/c/Users/me/app"));
    assert!(!rules.belongs(0, "C:\\Users\\me\\apple"));
    assert!(
        !rules.belongs(0, "/mnt/cm-host/c/users/me/app"),
        "Linux paths keep case"
    );
}

#[test]
fn a_sibling_with_the_same_code_does_not_belong() {
    // `/Users/me/work/app-old` and `/Users/me/work/app/old` share a code.
    let rules = mac();
    assert!(matches!(
        rules.route("-Users-me-work-app-old"),
        Route::Library { folder: 0, .. }
    ));
    assert!(rules.belongs(0, "/Users/me/work/app/old"));
    assert!(!rules.belongs(0, "/Users/me/work/app-old"));
    assert!(!rules.belongs(0, "/Users/me/work"));
    assert!(!rules.belongs(7, "/Users/me/work/app"));
}

#[test]
fn a_library_folder_is_shown_under_one_name_only() {
    let rules = mac();
    assert_eq!(
        rules.shown_name("-Users-me-work-app-src"),
        Some(("-Users-me-work-app-src".into(), 0))
    );
    assert_eq!(rules.shown_name("-Users-me-other"), None);
    // `-h-p-b` would show as `-g-a-b`, but that name leads to the other folder's `-h-q`.
    let crossed = Rules::new(vec![
        Folder::new("/g/a", "/h/p"),
        Folder::new("/g/a/b", "/h/q"),
    ]);
    assert_eq!(crossed.guest_name("-h-p-b"), Some(("-g-a-b".into(), 0)));
    assert_eq!(crossed.shown_name("-h-p-b"), None);
    assert_eq!(crossed.shown_name("-h-q"), Some(("-g-a-b".into(), 1)));
}

#[test]
fn only_conversation_records_are_protected() {
    assert!(is_protected("0b4d5f6e-1111-4222-8333-944455556666.jsonl"));
    assert!(is_protected("agent-a1b2.jsonl"));
    for other in [
        "custom-title.json",
        "memory",
        "x.txt",
        "agent-a1b2.meta.json",
    ] {
        assert!(!is_protected(other), "{other}");
    }
    assert_eq!(
        session_of("0b4d5f6e-1111-4222-8333-944455556666.jsonl"),
        Some("0b4d5f6e-1111-4222-8333-944455556666")
    );
    assert_eq!(session_of("agent-a1b2.jsonl"), None);
}

#[test]
fn the_first_named_working_directory_is_read_within_the_limit() {
    let text = "not json\n{\"type\":\"summary\"}\n{\"type\":\"user\",\"cwd\":\"/Users/me/work/app\"}\n{\"cwd\":\"/other\"}\n";
    assert_eq!(
        transcript_cwd(text.as_bytes(), 4096).as_deref(),
        Some("/Users/me/work/app")
    );
    assert_eq!(transcript_cwd(text.as_bytes(), 20), None);
    assert_eq!(transcript_cwd(&b""[..], 4096), None);
}

#[test]
fn origins_are_one_json_line() {
    let origin = Origin {
        session: "s".into(),
        project: "-p".into(),
        account: "a".into(),
        at: 7,
    };
    let line = origin.line();
    assert!(line.ends_with('\n') && line.matches('\n').count() == 1);
    assert_eq!(
        serde_json::from_str::<Origin>(line.trim_end()).unwrap(),
        origin
    );
}

#[test]
fn registrations_name_the_open_conversation() {
    let found = registered(
        br#"{"pid":52747,"sessionId":"0b4d5f6e-1111-4222-8333-944455556666","cwd":"/x","status":"busy","updatedAt":1}"#,
    )
    .unwrap();
    assert_eq!(found.pid, 52747);
    assert_eq!(found.session, "0b4d5f6e-1111-4222-8333-944455556666");
    assert!(found.busy);
    assert!(
        !found.desktop,
        "Claude Code's own registration says nothing of Claude Desktop"
    );
    let desktop = registered(
        br#"{"pid":4242,"sessionId":"0b4d5f6e-1111-4222-8333-944455556666","status":"idle","cmDesktop":true}"#,
    )
    .unwrap();
    assert!(desktop.desktop && !desktop.busy);
    assert!(
        !registered(
            br#"{"pid":1,"sessionId":"0b4d5f6e-1111-4222-8333-944455556666","status":"idle"}"#
        )
        .unwrap()
        .busy
    );
    for broken in [
        &b"{}"[..],
        b"not json",
        br#"{"pid":-1,"sessionId":"0b4d5f6e-1111-4222-8333-944455556666"}"#,
        br#"{"pid":1,"sessionId":"../x"}"#,
    ] {
        assert_eq!(registered(broken), None);
    }
}

#[test]
fn a_registration_is_at_work_unless_it_says_it_is_idle() {
    let found = |status: &str| {
        let line =
            format!(r#"{{"pid":1,"sessionId":"0b4d5f6e-1111-4222-8333-944455556666"{status}}}"#);
        let found = registered(line.as_bytes()).unwrap();
        (found.busy, found.at_work)
    };
    assert_eq!(found(r#","status":"busy""#), (true, true));
    assert_eq!(found(r#","status":"waiting""#), (false, true));
    assert_eq!(found(r#","status":"shell""#), (false, true));
    assert_eq!(found(r#","status":"idle""#), (false, false));
    // An old one says nothing; the account's helper passes that on as null.
    assert_eq!(found(""), (false, true), "not known");
    assert_eq!(found(r#","status":null"#), (false, true));
}

#[test]
fn a_path_that_leaves_the_folder_again_is_not_inside_it() {
    let rules = mac();
    for cwd in [
        "/Users/me/work/app/../secret",
        "/Users/me/work/app/..",
        "/Users/me/work/app/src/../../../x",
    ] {
        assert!(!rules.belongs(0, cwd), "{cwd}");
    }
    assert!(rules.belongs(0, "/Users/me/work/app/..hidden/a..b"));
    let windows = Rules::new(vec![Folder::new("/mnt/cm-host/c/app", "C:\\app")]);
    assert!(!windows.belongs(0, "C:\\app\\..\\secret"));
    assert!(!windows.belongs(0, "C:/app/../secret"));
}
