use serde_json::json;

use super::*;

#[test]
fn a_cursor_is_the_daemons_own_two_numbers() {
    assert_eq!(Cursor::parse("0.0"), Some(Cursor { end: 0, walked: 0 }));
    let cursor = Cursor {
        end: 4096,
        walked: 25,
    };
    assert_eq!(Cursor::parse(&cursor.word()), Some(cursor));
    for refused in [
        "",
        "1",
        ".1",
        "1.",
        "a.b",
        "1.2.3",
        "-1.2",
        "+1.2",
        "1.+2",
        " 1.2",
        "1.101",
        "99999999999999999999.1",
    ] {
        assert_eq!(Cursor::parse(refused), None, "{refused:?}");
    }
}

#[test]
fn only_a_whole_page_from_the_reader_is_taken() {
    let page = parse(br#"{"prompts":["b","a"],"end":120,"walked":2,"more":true}"#).unwrap();
    assert_eq!(
        page,
        PromptHistoryPage {
            prompts: vec!["b".to_owned(), "a".to_owned()],
            next: Some("120.2".to_owned()),
        }
    );
    let last = parse(br#"{"prompts":[],"end":0,"walked":0,"more":false}"#).unwrap();
    assert_eq!(last.next, None);
    let crowded = json!({
        "prompts": vec!["x"; PROMPT_HISTORY_PAGE + 1],
        "end": 1,
        "walked": PROMPT_HISTORY_PAGE + 1,
        "more": true,
    });
    for refused in [
        b"{}".to_vec(),
        Vec::new(),
        br#"{"prompts":[]}"#.to_vec(),
        crowded.to_string().into_bytes(),
        br#"{"prompts":[],"end":1,"walked":101,"more":false}"#.to_vec(),
        br#"{"prompts":[],"end":1,"walked":1,"more":false,"other":1}"#.to_vec(),
    ] {
        assert_eq!(
            parse(&refused),
            None,
            "{}",
            String::from_utf8_lossy(&refused)
        );
    }
}

/// `read.py` run here as Linux runs it, on histories made up for each test.
#[cfg(unix)]
mod reader {
    use std::io::Write;
    use std::path::{Path, PathBuf};

    use serde_json::{Value, json};

    use super::*;

    const SESSION: &str = "11111111-2222-4333-8444-555555555555";
    const OTHER: &str = "99999999-8888-4777-8666-555555555555";

    fn home() -> tempfile::TempDir {
        let home = tempfile::tempdir().unwrap();
        std::fs::create_dir_all(home.path().join(".claude/paste-cache")).unwrap();
        home
    }

    fn history(home: &Path) -> PathBuf {
        home.join(".claude/history.jsonl")
    }

    /// A line as Claude Code writes one.
    fn sent(display: &str, project: &str, session: &str) -> String {
        json!({
            "display": display,
            "pastedContents": {},
            "timestamp": 1_766_000_000_000_u64,
            "project": project,
            "sessionId": session,
        })
        .to_string()
    }

    fn write_lines(home: &Path, lines: &[String]) {
        let mut text = lines.join("\n");
        text.push('\n');
        std::fs::write(history(home), text).unwrap();
    }

    fn append(home: &Path, line: &str) {
        let mut file = std::fs::OpenOptions::new()
            .append(true)
            .open(history(home))
            .unwrap();
        writeln!(file, "{line}").unwrap();
    }

    fn read_with(
        home: &Path,
        folder: &str,
        session: Option<&str>,
        after: Option<&str>,
        env: &[(&str, &str)],
    ) -> PromptHistoryPage {
        let after = after.map(|after| Cursor::parse(after).expect("a cursor"));
        let argv = argv(folder, session, after);
        let mut command = std::process::Command::new(&argv[0]);
        command.args(&argv[1..]).env_clear().env("HOME", home);
        if let Ok(path) = std::env::var("PATH") {
            command.env("PATH", path);
        }
        command.envs(env.iter().copied());
        let output = cm_platform::std_child_output(&mut command).unwrap();
        assert!(output.status.success(), "{:?}", output.status);
        parse(&output.stdout).expect("a page")
    }

    fn read_page(
        home: &Path,
        folder: &str,
        session: Option<&str>,
        after: Option<&str>,
    ) -> PromptHistoryPage {
        read_with(home, folder, session, after, &[])
    }

    /// Every prompt found, page after page.
    fn read_all(home: &Path, folder: &str, session: Option<&str>) -> Vec<String> {
        let mut prompts = Vec::new();
        let mut after = None;
        loop {
            let page = read_page(home, folder, session, after.as_deref());
            prompts.extend(page.prompts);
            match page.next {
                Some(next) => after = Some(next),
                None => return prompts,
            }
        }
    }

    fn numbered(range: impl DoubleEndedIterator<Item = usize>) -> Vec<String> {
        range.rev().map(|n| format!("p{n}")).collect()
    }

    #[test]
    fn only_prompts_sent_in_the_folder_itself_count() {
        let home = home();
        write_lines(
            home.path(),
            &[
                sent("here", "/work/app", OTHER),
                sent("elsewhere", "/work/other", OTHER),
                sent("below", "/work/app/src", OTHER),
                sent("above", "/work", OTHER),
                sent("slashed", "/work/app/", OTHER),
                sent("longer", "/work/app2", OTHER),
            ],
        );
        assert_eq!(read_all(home.path(), "/work/app", None), ["here"]);
        assert_eq!(read_all(home.path(), "/work/app/", None), ["here"]);
        assert_eq!(read_all(home.path(), "/work/app/src", None), ["below"]);
        assert!(read_all(home.path(), "/nowhere", None).is_empty());
    }

    #[test]
    fn newest_first_by_place_in_the_file_the_conversations_own_first_and_repeats_kept() {
        let home = home();
        let at = |display: &str, session: &str, timestamp: u64| {
            json!({
                "display": display,
                "pastedContents": {},
                "timestamp": timestamp,
                "project": "/w/專案",
                "sessionId": session,
            })
            .to_string()
        };
        write_lines(
            home.path(),
            &[
                at("one", OTHER, 30),
                at("mine", SESSION, 10),
                at("two", OTHER, 20),
                at("two", OTHER, 40),
                at("late clock", OTHER, 1),
            ],
        );
        assert_eq!(
            read_all(home.path(), "/w/專案", None),
            ["late clock", "two", "two", "mine", "one"]
        );
        assert_eq!(
            read_all(home.path(), "/w/專案", Some(SESSION)),
            ["mine", "late clock", "two", "two", "one"]
        );
    }

    #[test]
    fn a_hundred_prompts_at_most_in_pages_of_twenty_five() {
        let home = home();
        let lines: Vec<String> = (0..150)
            .map(|n| sent(&format!("p{n}"), "/w", OTHER))
            .collect();
        write_lines(home.path(), &lines);
        let first = read_page(home.path(), "/w", None, None);
        assert_eq!(first.prompts, numbered(125..150));
        assert_eq!(read_all(home.path(), "/w", None), numbered(50..150));

        let mut lines = vec![sent("old mine", "/w", SESSION)];
        lines.extend((0..100).map(|n| sent(&format!("p{n}"), "/w", OTHER)));
        write_lines(home.path(), &lines);
        assert_eq!(
            read_all(home.path(), "/w", Some(SESSION)),
            numbered(0..100),
            "the conversation's own prompts come first only among the newest hundred"
        );
    }

    #[test]
    fn later_pages_hold_still_while_prompts_are_sent() {
        let home = home();
        let lines: Vec<String> = (0..40)
            .map(|n| sent(&format!("p{n}"), "/w", OTHER))
            .collect();
        write_lines(home.path(), &lines);
        let first = read_page(home.path(), "/w", None, None);
        assert_eq!(first.prompts, numbered(15..40));
        append(home.path(), &sent("new", "/w", OTHER));
        let second = read_page(home.path(), "/w", None, first.next.as_deref());
        assert_eq!(second.prompts, numbered(0..15));
        assert_eq!(second.next, None);
        assert_eq!(read_page(home.path(), "/w", None, None).prompts[0], "new");
    }

    #[test]
    fn lines_claude_code_would_not_walk_are_passed_over() {
        let home = home();
        let line = |value: Value| value.to_string();
        let mut text = [
            sent("first", "/w", OTHER),
            "{not json".to_owned(),
            line(json!(["/w"])),
            line(json!("/w")),
            line(json!({"display": 7, "timestamp": 1, "project": "/w"})),
            line(json!({"timestamp": 1, "project": "/w"})),
            line(json!({"display": "no time", "project": "/w"})),
            line(json!({"display": "string time", "timestamp": "1", "project": "/w"})),
            line(json!({"display": "true time", "timestamp": true, "project": "/w"})),
            r#"{"display":"nan time","timestamp":NaN,"project":"/w"}"#.to_owned(),
            line(json!({"display": "no project", "timestamp": 1})),
            line(json!({"display": "", "timestamp": 1, "project": "/w"})),
            line(json!({"display": " \n ", "timestamp": 1, "project": "/w"})),
            line(json!({"display": "no session", "timestamp": 1, "project": "/w"})),
            line(json!({
                "display": "odd fields",
                "timestamp": 1.5,
                "project": "/w",
                "sessionId": 3,
                "pastedContents": null,
            })),
            r#"{"display":"half \ud800 pair","timestamp":1,"project":"/w"}"#.to_owned(),
            String::new(),
        ]
        .join("\n")
        .into_bytes();
        text.extend_from_slice(b"\n{\"display\":\"bad \xff byte\",");
        text.extend_from_slice(br#""timestamp":1,"project":"/w"}"#);
        text.push(b'\n');
        text.extend_from_slice(sent("last", "/w", OTHER).as_bytes());
        std::fs::write(history(home.path()), text).unwrap();
        assert_eq!(
            read_all(home.path(), "/w", None),
            [
                "last",
                "bad \u{fffd} byte",
                "half \u{fffd} pair",
                "odd fields",
                "no session",
                "first",
            ],
            "unreadable bytes read as Claude Code reads them"
        );
    }

    #[test]
    fn a_line_too_long_is_passed_over_and_a_prompt_is_cut_to_what_may_be_sent() {
        let home = home();
        let huge = json!({"display": "y".repeat(5 << 20), "timestamp": 1, "project": "/w"});
        let long = "x".repeat(MAX_SEND_CHARS + 10);
        write_lines(
            home.path(),
            &[
                sent("before", "/w", OTHER),
                huge.to_string(),
                sent(&long, "/w", OTHER),
                sent("after", "/w", OTHER),
            ],
        );
        let all = read_all(home.path(), "/w", None);
        assert_eq!(all.len(), 3);
        assert_eq!(all[0], "after");
        assert_eq!(all[1], &long[..MAX_SEND_CHARS]);
        assert_eq!(all[2], "before");
    }

    #[test]
    fn a_page_stops_short_of_too_many_characters() {
        let home = home();
        let big = "z".repeat(150_000);
        let lines: Vec<String> = (0..10)
            .map(|n| sent(&format!("{n}{big}"), "/w", OTHER))
            .collect();
        write_lines(home.path(), &lines);
        let first = read_page(home.path(), "/w", None, None);
        assert!(
            first.prompts.len() < 10 && first.next.is_some(),
            "{}",
            first.prompts.len()
        );
        assert_eq!(read_all(home.path(), "/w", None).len(), 10);
    }

    #[test]
    fn prompts_further_back_than_the_reader_goes_are_not_found() {
        let home = home();
        let mut file = std::fs::File::create(history(home.path())).unwrap();
        writeln!(file, "{}", sent("too far", "/w", OTHER)).unwrap();
        let filler = format!("{}\n", sent("elsewhere", "/x", OTHER));
        file.write_all(filler.repeat((65 << 20) / filler.len() + 1).as_bytes())
            .unwrap();
        writeln!(file, "{}", sent("near", "/w", OTHER)).unwrap();
        drop(file);
        assert_eq!(read_all(home.path(), "/w", None), ["near"]);
    }

    #[test]
    fn a_history_that_is_a_link_or_not_a_file_gives_nothing() {
        let home = home();
        let nothing = PromptHistoryPage {
            prompts: Vec::new(),
            next: None,
        };
        assert_eq!(
            read_page(home.path(), "/w", None, None),
            nothing,
            "none yet"
        );
        let elsewhere = home.path().join("elsewhere.jsonl");
        std::fs::write(&elsewhere, format!("{}\n", sent("linked", "/w", OTHER))).unwrap();
        std::os::unix::fs::symlink(&elsewhere, history(home.path())).unwrap();
        assert_eq!(read_page(home.path(), "/w", None, None), nothing, "a link");
        std::fs::remove_file(history(home.path())).unwrap();
        std::fs::create_dir(history(home.path())).unwrap();
        assert_eq!(
            read_page(home.path(), "/w", None, None),
            nothing,
            "a folder"
        );
    }

    #[test]
    fn pasted_text_comes_back_in_its_place_where_it_is_still_kept() {
        let home = home();
        let cache = home.path().join(".claude/paste-cache");
        std::fs::write(cache.join("0123abcd.txt"), "kept\nbeside").unwrap();
        let outside = home.path().join("outside.txt");
        std::fs::write(&outside, "not this").unwrap();
        std::os::unix::fs::symlink(&outside, cache.join("0badf00d.txt")).unwrap();
        let pasted = |display: &str, contents: Value| {
            json!({"display": display, "pastedContents": contents, "timestamp": 1, "project": "/w"})
                .to_string()
        };
        let text = |id: u32, content: &str| json!({"id": id, "type": "text", "content": content});
        let kept = |id: u32, hash: &str| json!({"id": id, "type": "text", "contentHash": hash});
        write_lines(
            home.path(),
            &[
                pasted(
                    "inline [Pasted text #1 +2 lines] end",
                    json!({"1": text(1, "a\nb\nc")}),
                ),
                pasted(
                    "cached [Pasted text #2 +1 lines]",
                    json!({"2": kept(2, "0123abcd")}),
                ),
                pasted("gone [Pasted text #3]", json!({"3": kept(3, "ffff0000")})),
                pasted("linked [Pasted text #4]", json!({"4": kept(4, "0badf00d")})),
                pasted(
                    "escape [Pasted text #5]",
                    json!({"5": kept(5, "../../outside")}),
                ),
                pasted("picture [Image #1] here", json!({})),
                pasted("unlisted [Pasted text #9 +3 lines]", json!({})),
                pasted(
                    "twice [Pasted text #1] [Pasted text #1]",
                    json!({"1": text(1, "t")}),
                ),
            ],
        );
        assert_eq!(
            read_all(home.path(), "/w", None),
            [
                "twice t t",
                "unlisted [Pasted text #9 +3 lines]",
                "picture [Image #1] here",
                "escape [Pasted text #5]",
                "linked [Pasted text #4]",
                "gone [Pasted text #3]",
                "cached kept\nbeside",
                "inline a\nb\nc end",
            ]
        );
    }

    #[test]
    fn claude_codes_own_variable_moves_the_history() {
        let home = home();
        write_lines(home.path(), &[sent("default place", "/w", OTHER)]);
        let elsewhere = home.path().join("config");
        std::fs::create_dir(&elsewhere).unwrap();
        std::fs::write(
            elsewhere.join("history.jsonl"),
            format!("{}\n", sent("moved", "/w", OTHER)),
        )
        .unwrap();
        let config = elsewhere.to_str().unwrap();
        let moved = read_with(
            home.path(),
            "/w",
            None,
            None,
            &[("CLAUDE_CONFIG_DIR", config)],
        );
        assert_eq!(moved.prompts, ["moved"]);
        let relative = read_with(
            home.path(),
            "/w",
            None,
            None,
            &[("CLAUDE_CONFIG_DIR", "config")],
        );
        assert_eq!(relative.prompts, ["default place"]);
    }

    #[test]
    fn a_folder_named_through_a_link_finds_what_was_sent_in_it() {
        let home = home();
        let real = home.path().join("real");
        std::fs::create_dir(&real).unwrap();
        let real = real.canonicalize().unwrap();
        let link = home.path().join("link");
        std::os::unix::fs::symlink(&real, &link).unwrap();
        write_lines(
            home.path(),
            &[sent("sent here", real.to_str().unwrap(), OTHER)],
        );
        assert_eq!(
            read_all(home.path(), link.to_str().unwrap(), None),
            ["sent here"]
        );
    }
}
