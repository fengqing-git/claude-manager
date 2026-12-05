use std::path::Path;

use base64::Engine;
use base64::engine::general_purpose::STANDARD;
use cm_model::Preferences;
use cm_proto::{AddChatFile, ApiError, ErrorCode, MAX_CHAT_FILE_BYTES};
use pretty_assertions::assert_eq;
use tokio::sync::watch;

use super::name::safe_name;
use super::*;
use crate::chat::engines::testing::Memory;
use crate::chat::{ChatService, DaemonArchive, Surroundings};
use crate::chat_host::ChatHosts;
use crate::events::EventBus;

fn instance(number: u8) -> InstanceId {
    format!("0194e3a0-0000-7000-8000-0000000000{number:02}")
        .parse()
        .unwrap()
}

fn whole(data: &[u8]) -> AddChatFile {
    AddChatFile {
        instance: instance(1),
        name: "notes.txt".into(),
        data: STANDARD.encode(data),
        upload: None,
        offset: None,
        total: None,
    }
}

fn part(data: &[u8], upload: Option<&str>, offset: u32, total: usize) -> AddChatFile {
    AddChatFile {
        upload: upload.map(str::to_owned),
        offset: Some(offset),
        total: Some(u32::try_from(total).unwrap()),
        ..whole(data)
    }
}

fn more(files: &Files, request: &AddChatFile) -> (String, u32) {
    match files.add(request) {
        Ok(Added::More { id, next }) => (id, next),
        Ok(Added::Whole(_)) => panic!("whole already"),
        Err(error) => panic!("{error}"),
    }
}

fn done(files: &Files, request: &AddChatFile) -> WholeFile {
    match files.add(request) {
        Ok(Added::Whole(file)) => file,
        Ok(Added::More { next, .. }) => panic!("more from {next}"),
        Err(error) => panic!("{error}"),
    }
}

fn refused(files: &Files, request: &AddChatFile) -> ApiError {
    match files.add(request) {
        Ok(_) => panic!("taken: {request:?}"),
        Err(error) => error,
    }
}

fn is_hex_id(id: &str) -> bool {
    id.len() == 32 && id.bytes().all(|byte| byte.is_ascii_hexdigit())
}

#[test]
fn a_whole_file_is_taken_at_once() {
    let files = Files::default();
    let file = done(&files, &whole(b"hello"));
    assert!(is_hex_id(&file.id), "{}", file.id);
    assert_eq!(
        (file.name.as_str(), &file.content[..]),
        ("notes.txt", &b"hello"[..])
    );
    let empty = done(&files, &whole(b""));
    assert!(empty.content.is_empty() && empty.id != file.id);
    let empty_in_parts = done(&files, &part(b"", None, 0, 0));
    assert!(empty_in_parts.content.is_empty());
}

#[test]
fn parts_are_put_together_in_order() {
    let files = Files::default();
    let (id, next) = more(&files, &part(b"abc", None, 0, 7));
    assert!(is_hex_id(&id), "{id}");
    assert_eq!(next, 3);
    // The name is the first part's.
    let second = AddChatFile {
        name: "other".into(),
        ..part(b"de", Some(&id), 3, 7)
    };
    assert_eq!(more(&files, &second), (id.clone(), 5));
    let file = done(&files, &part(b"fg", Some(&id), 5, 7));
    assert_eq!(file.id, id);
    assert_eq!(
        (file.name.as_str(), &file.content[..]),
        ("notes.txt", &b"abcdefg"[..])
    );
    let after = refused(&files, &part(b"", Some(&id), 7, 7));
    assert_eq!(after.code, ErrorCode::NotFound, "taken once");
}

#[test]
fn a_part_out_of_place_is_refused_and_the_upload_stays() {
    let files = Files::default();
    let (id, _) = more(&files, &part(b"abc", None, 0, 6));
    for (request, next) in [
        (part(b"def", Some(&id), 0, 6), Some("3")),
        (part(b"def", Some(&id), 4, 6), Some("3")),
        (
            AddChatFile {
                offset: None,
                ..part(b"def", Some(&id), 0, 6)
            },
            Some("3"),
        ),
        // Past the end, and nothing at all.
        (part(b"defg", Some(&id), 3, 6), None),
        (part(b"", Some(&id), 3, 6), None),
    ] {
        let error = refused(&files, &request);
        assert_eq!(error.code, ErrorCode::InvalidRequest, "{request:?}");
        assert_eq!(error.param("reason"), Some("partOrder"), "{request:?}");
        assert_eq!(error.param("next"), next, "{request:?}");
    }
    // A first part that is none.
    for request in [
        part(b"abc", None, 3, 6),
        part(b"", None, 0, 6),
        part(b"abcdefg", None, 0, 6),
        AddChatFile {
            total: None,
            ..part(b"abc", Some(&id), 3, 6)
        },
    ] {
        let error = refused(&files, &request);
        assert_eq!(error.param("reason"), Some("partOrder"), "{request:?}");
    }
    assert_eq!(
        done(&files, &part(b"def", Some(&id), 3, 6)).content,
        b"abcdef"
    );
}

#[test]
fn an_upload_belongs_to_its_account_and_total() {
    let files = Files::default();
    let (id, _) = more(&files, &part(b"abc", None, 0, 6));
    let elsewhere = AddChatFile {
        instance: instance(2),
        ..part(b"def", Some(&id), 3, 6)
    };
    for request in [
        elsewhere,
        part(b"def", Some(&id), 3, 7),
        part(b"def", Some("nothing"), 3, 6),
    ] {
        let error = refused(&files, &request);
        assert_eq!(error.code, ErrorCode::NotFound, "{request:?}");
        assert_eq!(error.param("what"), Some("file upload"));
    }
    done(&files, &part(b"def", Some(&id), 3, 6));
}

#[test]
fn thirty_mebibytes_are_the_most() {
    let files = Files::default();
    let most = vec![7; MAX_CHAT_FILE_BYTES];
    assert_eq!(
        done(&files, &whole(&most)).content.len(),
        MAX_CHAT_FILE_BYTES
    );
    let over = vec![7; MAX_CHAT_FILE_BYTES + 1];
    for request in [
        whole(&over),
        part(b"a", None, 0, MAX_CHAT_FILE_BYTES + 1),
        AddChatFile {
            data: "A".repeat(base64_len(MAX_CHAT_FILE_BYTES) + 4),
            ..whole(b"")
        },
    ] {
        let error = refused(&files, &request);
        assert_eq!(error.code, ErrorCode::InvalidRequest);
        assert_eq!(error.param("reason"), Some("tooLarge"));
        assert_eq!(error.param("limit"), Some("31457280"));
    }
    let not_base64 = AddChatFile {
        data: "not base64!".into(),
        ..whole(b"")
    };
    assert_eq!(refused(&files, &not_base64).code, ErrorCode::InvalidRequest);
}

#[test]
fn only_so_many_files_and_bytes_are_on_their_way() {
    let files = Files::default();
    let mut waiting = Vec::new();
    for _ in 0..MAX_FILES {
        waiting.push(more(&files, &part(b"a", None, 0, 2)).0);
    }
    assert_eq!(refused(&files, &whole(b"x")).code, ErrorCode::Busy);
    assert_eq!(
        refused(&files, &part(b"a", None, 0, 2)).code,
        ErrorCode::Busy
    );
    // A file that is whole keeps its room until it is written.
    let writing = done(&files, &part(b"b", Some(&waiting[0]), 1, 2));
    assert_eq!(refused(&files, &whole(b"x")).code, ErrorCode::Busy);
    drop(writing);
    done(&files, &whole(b"x"));

    let files = Files::default();
    let large = MAX_BYTES / MAX_CHAT_FILE_BYTES;
    for _ in 0..large {
        more(&files, &part(b"a", None, 0, MAX_CHAT_FILE_BYTES));
    }
    assert_eq!(
        refused(&files, &part(b"a", None, 0, MAX_CHAT_FILE_BYTES)).code,
        ErrorCode::Busy
    );
    more(&files, &part(b"a", None, 0, 2));
}

#[tokio::test(start_paused = true)]
async fn an_upload_nobody_goes_on_with_is_forgotten() {
    let files = Files::default();
    let (kept, _) = more(&files, &part(b"a", None, 0, 3));
    let (left, _) = more(&files, &part(b"a", None, 0, 3));
    tokio::time::advance(LIFETIME - Duration::from_secs(1)).await;
    more(&files, &part(b"b", Some(&kept), 1, 3));
    tokio::time::advance(Duration::from_secs(1)).await;
    let error = refused(&files, &part(b"b", Some(&left), 1, 3));
    assert_eq!(error.code, ErrorCode::NotFound);
    done(&files, &part(b"c", Some(&kept), 2, 3));
    assert_eq!(files.files.available_permits(), MAX_FILES);
    assert_eq!(files.bytes.available_permits(), MAX_BYTES);
}

/// A chat service with nothing running, for what its looking over does.
fn service(folder: &Path) -> Arc<ChatService> {
    let (_, preferences) = watch::channel(Preferences::default());
    ChatService::new(Surroundings {
        hosts: ChatHosts::new(
            &folder.join("data"),
            &folder.join("run"),
            EventBus::new(),
            preferences,
            Duration::from_secs(60),
        ),
        accounts: Arc::new(|_| true),
        archive: Arc::new(DaemonArchive::default()),
        engines: Arc::new(Memory::default()),
    })
}

#[tokio::test(start_paused = true)]
async fn the_services_looking_over_lets_go_of_an_upload_left_half_done() {
    let folder = tempfile::tempdir().unwrap();
    let service = service(folder.path());
    more(&service.files, &part(b"a", None, 0, 3));
    tokio::time::advance(LIFETIME - Duration::from_secs(1)).await;
    service.sweep(Instant::now());
    assert_eq!(service.files.files.available_permits(), MAX_FILES - 1);
    assert_eq!(service.files.bytes.available_permits(), MAX_BYTES - 3);
    tokio::time::advance(Duration::from_secs(1)).await;
    service.sweep(Instant::now());
    assert_eq!(service.files.files.available_permits(), MAX_FILES);
    assert_eq!(service.files.bytes.available_permits(), MAX_BYTES);
}

#[test]
fn names_keep_letters_digits_and_their_extension() {
    for (given, safe) in [
        ("report.pdf", "report.pdf"),
        ("Q3 budget (final).xlsx", "Q3_budget__final_.xlsx"),
        ("財務報告 2026.xlsx", "財務報告_2026.xlsx"),
        ("議事録・第１回.docx", "議事録_第１回.docx"),
        ("Ünïcode_ñ-9.txt", "Ünïcode_ñ-9.txt"),
        // As a Mac may spell them, marks apart.
        ("re\u{301}sume\u{301}.pdf", "re\u{301}sume\u{301}.pdf"),
        ("か\u{3099}.txt", "か\u{3099}.txt"),
        ("../../etc/passwd", "_.._etc_passwd"),
        ("..\\..\\x.bat", "_.._x.bat"),
        (".env", "env"),
        ("...", "file"),
        ("", "file"),
        ("-rf", "-rf"),
        ("$(reboot);'\"`.sh", "__reboot_____.sh"),
        ("a\nb\tc\u{202e}d\u{200b}e\u{feff}.txt", "a_b_c_d_e_.txt"),
        ("a@b#L1-2:c.md", "a_b_L1-2_c.md"),
        ("📎.pdf", "_.pdf"),
        // An `@path` is read up to its last ASCII letter, digit or `_`.
        ("報告", "報告_"),
        ("notes.備份", "notes.備份_"),
        ("draft.", "draft"),
        ("draft-", "draft-_"),
    ] {
        assert_eq!(safe_name(given), safe, "{given:?}");
    }
}

#[test]
fn long_names_are_cut_in_front_of_the_extension() {
    let long = safe_name(&format!("{}.xlsx", "a".repeat(300)));
    assert_eq!(long, format!("{}.xlsx", "a".repeat(95)));
    // 200 bytes at the most: 65 three-byte characters and `.pdf`.
    let chinese = safe_name(&format!("{}.pdf", "報".repeat(90)));
    assert_eq!(chinese, format!("{}.pdf", "報".repeat(65)));
    assert_eq!(safe_name(&"b".repeat(300)), "b".repeat(100));
    // Too long to be an extension.
    let odd = safe_name(&format!("x.{}", "y".repeat(200)));
    assert_eq!(odd, format!("x.{}", "y".repeat(98)));
    let marks = safe_name(&"報".repeat(200));
    assert_eq!(marks, format!("{}_", "報".repeat(66)));
}

/// Whatever the name, the path holds nothing the app refuses to put after `@`: whitespace,
/// quotes, control or format characters.
#[test]
fn no_character_a_mention_cannot_hold_is_kept() {
    // Unicode's format characters (general category Cf).
    const FORMAT: &[(u32, u32)] = &[
        (0xad, 0xad),
        (0x600, 0x605),
        (0x61c, 0x61c),
        (0x6dd, 0x6dd),
        (0x70f, 0x70f),
        (0x890, 0x891),
        (0x8e2, 0x8e2),
        (0x180e, 0x180e),
        (0x200b, 0x200f),
        (0x202a, 0x202e),
        (0x2060, 0x2064),
        (0x2066, 0x206f),
        (0xfeff, 0xfeff),
        (0xfff9, 0xfffb),
        (0x110bd, 0x110bd),
        (0x110cd, 0x110cd),
        (0x13430, 0x1343f),
        (0x1bca0, 0x1bca3),
        (0x1d173, 0x1d17a),
        (0xe0001, 0xe0001),
        (0xe0020, 0xe007f),
    ];
    for character in '\0'..=char::MAX {
        let safe = safe_name(&format!("a{character}a"));
        for kept in safe.chars() {
            let code = u32::from(kept);
            assert!(
                !kept.is_whitespace()
                    && !kept.is_control()
                    && !matches!(kept, '"' | '\'' | '/' | '\\')
                    && !FORMAT
                        .iter()
                        .any(|(from, to)| (*from..=*to).contains(&code)),
                "{character:?} left {kept:?}"
            );
        }
    }
}
