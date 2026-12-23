use serde_json::{Value, json};

use super::*;

fn start() -> Value {
    json!({"title": "Fix login", "prompt": "Fix it.", "context": "Read CLAUDE.md first.",
        "worktree": false, "folder": null})
}

fn with(key: &str, value: Value) -> Value {
    let mut start = start();
    start[key] = value;
    start
}

fn request(folder: Option<&str>, is_worktree: bool, is_asked: bool) -> StartRequest {
    StartRequest {
        title: "Fix login".to_owned(),
        prompt: "Fix it.".to_owned(),
        context: "Read CLAUDE.md first.".to_owned(),
        is_worktree,
        folder: folder.map(str::to_owned),
        is_asked,
    }
}

#[test]
fn a_start_request_is_taken_when_it_is_in_bounds() {
    assert_eq!(
        parse_start(Some(&with("isAsked", json!(true)))),
        Some(request(None, false, true))
    );
    let mut there = with("folder", json!("/work/app"));
    there["worktree"] = json!(true);
    assert_eq!(
        parse_start(Some(&there)),
        Some(request(Some("/work/app"), true, false))
    );
    let mut bare = start();
    bare.as_object_mut().map(|start| start.remove("context"));
    let mut plain = request(None, false, false);
    plain.context = String::new();
    assert_eq!(parse_start(Some(&bare)), Some(plain));
}

#[test]
fn a_start_request_is_refused_when_anything_is_out_of_bounds() {
    for bad in [
        Value::Null,
        json!("Fix login"),
        with("title", json!("   ")),
        with("title", json!(7)),
        with("prompt", json!("")),
        with("prompt", json!("x".repeat(20_001))),
        with("context", json!("x".repeat(20_001))),
        with("context", json!(["x"])),
        with("folder", json!("relative")),
        with("folder", json!("/work/../etc")),
        with("folder", json!("/work/\u{7}")),
        with("folder", json!(format!("/{}", "d".repeat(4096)))),
    ] {
        assert_eq!(parse_start(Some(&bad)), None, "{bad}");
    }
}

#[test]
fn a_message_request_names_a_sub_session_by_an_id() {
    assert_eq!(
        parse_message(Some(&json!({"session": "tab-a1", "message": "Hi"}))),
        Some(MessageRequest {
            session: "tab-a1".to_owned(),
            message: "Hi".to_owned()
        })
    );
    assert_eq!(
        parse_message(Some(&json!({"session": "../x", "message": "Hi"}))),
        None
    );
    assert_eq!(
        parse_message(Some(&json!({"session": "tab-a1", "message": " "}))),
        None
    );
}

#[test]
fn a_sub_session_opens_with_its_title_so_the_conversation_goes_by_it() {
    let mut asked = request(None, false, false);
    asked.prompt = "Read @src/auth.rs.".to_owned();
    asked.context = String::new();
    let text = task_message(&asked, "Main", None);
    assert_eq!(text.split('\n').next(), Some("Fix login"));
    assert!(text.contains("Read ＠src/auth.rs."));
    assert!(text.contains("started from the conversation \"Main\""));
    assert!(!text.contains("Background"));
    assert!(!text.contains("Shared notes folder"));
}

#[test]
fn a_brief_goes_in_with_its_background_and_the_notes_folder() {
    let text = task_message(
        &request(None, false, false),
        "Main",
        Some("/home/claude1/.local/share/claude-manager/session-notes/abc"),
    );
    assert_eq!(
        text,
        "Fix login\n\nFix it.\n\n---\n\nBackground from the conversation that started this \
         one:\n\nRead CLAUDE.md first.\n\n---\n\n(Claude Manager: this is a sub-session started \
         from the conversation \"Main\". Each time you finish a turn, your last reply is passed \
         back to that conversation, so end with a short summary of what you did and found.)\n\n\
         Shared notes folder for this group of sessions (outside the repo; read siblings’ notes \
         there, leave hand-over notes or large findings there instead of pasting them into \
         messages): /home/claude1/.local/share/claude-manager/session-notes/abc"
    );
}

#[test]
fn reports_quote_each_last_reply_and_the_start_and_end_of_a_long_one() {
    let text = report_message(&[
        Report {
            id: "tab-1".to_owned(),
            title: "A".to_owned(),
            outcome: TurnOutcome::Answer,
            reply: "Done.\n\nSee @notes.md".to_owned(),
            switch: None,
        },
        Report {
            id: "tab-2".to_owned(),
            title: "B".to_owned(),
            outcome: TurnOutcome::Error,
            reply: String::new(),
            switch: None,
        },
        Report {
            id: "tab-3".to_owned(),
            title: "C".to_owned(),
            outcome: TurnOutcome::Answer,
            reply: "Done.".to_owned(),
            switch: Some("model Opus 5.6: not switched, Claude Code said \"no @opus\"".to_owned()),
        },
    ]);
    assert_eq!(
        text,
        format!(
            "{REPORT_HEAD}\n\n\"A\" (id tab-1) finished a turn. Its last reply:\n> Done.\n>\n> \
             See ＠notes.md\n\n\"B\" (id tab-2) stopped with an error.\n\n\"C\" (id tab-3) finished \
             a turn. The switch that waited there did not come about: model Opus 5.6: not \
             switched, Claude Code said \"no ＠opus\". Its last reply:\n> Done."
        )
    );
    let long = format!("{}{}", "a".repeat(700), "b".repeat(700));
    assert_eq!(
        excerpt(&long),
        format!("{}\n…\n{}", "a".repeat(300), "b".repeat(600))
    );
}

#[test]
fn a_parents_message_is_said_to_be_from_the_parent() {
    assert_eq!(
        parent_message("Main", " Also @x "),
        "[Message from the conversation that started this one, \"Main\"]\n\nAlso ＠x"
    );
}

#[test]
fn nothing_written_opens_with_what_the_box_would_act_on() {
    let mut asked = request(None, false, false);
    asked.title = title_line("/login").unwrap_or_default();
    asked.prompt = "/logout".to_owned();
    asked.context = "/c".to_owned();
    let texts = [
        task_message(&asked, "/x", None),
        report_message(&[Report {
            id: "t".to_owned(),
            title: "/x".to_owned(),
            outcome: TurnOutcome::Other,
            reply: "/y".to_owned(),
            switch: None,
        }]),
        parent_message("/x", "/y"),
    ];
    for text in texts {
        let start = text.trim_start();
        assert!(
            !start.starts_with(['/', '!', '#']),
            "{text} opens with what the box acts on"
        );
    }
}

#[test]
fn caps_follow_the_number_set_with_starts_never_fewer_than_the_default() {
    assert_eq!(
        caps(None),
        Caps {
            children: 8,
            account: 12,
            starts: 8
        }
    );
    assert_eq!(
        caps(Some(3)),
        Caps {
            children: 3,
            account: 3,
            starts: 8
        }
    );
    assert_eq!(
        caps(Some(20)),
        Caps {
            children: 20,
            account: 20,
            starts: 20
        }
    );
}

#[test]
fn a_switch_names_a_model_an_effort_or_both_and_sub_sessions_by_their_ids() {
    let parse = |input: serde_json::Value| parse_switch(Some(&input));
    let all = parse(json!({"model": " opus ", "effort": "xhigh", "isAsked": true}));
    assert_eq!(
        all,
        Some(SwitchRequest {
            sessions: Vec::new(),
            model: Some("opus".to_owned()),
            effort: Some("xhigh".to_owned()),
            is_asked: true,
        })
    );
    let named = parse(json!({"sessions": ["a-1", "b_2", "a-1"], "effort": "max", "model": null}));
    let named = named.expect("a request");
    assert_eq!(named.sessions, ["a-1", "b_2"], "each once");
    assert_eq!((named.model, named.is_asked), (None, false));
    for wrong in [
        json!({}),
        json!({"model": "", "effort": "  "}),
        json!({"sessions": ["a-1"]}),
        json!({"model": 5}),
        json!({"model": "opus\n/clear"}),
        json!({"model": "x".repeat(101)}),
        json!({"model": "opus", "sessions": "a-1"}),
        // Every open one is meant only where none is named at all.
        json!({"model": "opus", "sessions": []}),
        json!({"model": "opus", "sessions": ["../a"]}),
        json!({"model": "opus", "sessions": vec!["a"; 65]}),
    ] {
        assert_eq!(parse(wrong.clone()), None, "{wrong}");
    }
}
