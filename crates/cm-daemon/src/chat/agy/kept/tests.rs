use std::io::Write;

use cm_chat::agy::AgyCut;
use cm_proto::chat::{ChatImage, ChatItem, ImageType, ItemBody, Timestamp};
use pretty_assertions::assert_eq;
use serde_json::json;
use tempfile::TempDir;

use super::*;

const ONE: &str = "0f4e2c1a-7b3d-4e5f-8a9b-1c2d3e4f5a6b";
const OTHER: &str = "1f4e2c1a-7b3d-4e5f-8a9b-1c2d3e4f5a6b";

fn said(id: &str, print: &str) -> AgySaid {
    let kept = serde_json::json!({ "id": id, "at": "2026-01-02T03:04:05Z", "print": print });
    serde_json::from_value(kept).unwrap()
}

fn with_image(id: &str, image: &str) -> AgySaid {
    let images = vec![ChatImage {
        id: image.to_owned(),
        media_type: ImageType::Png,
        bytes: 3,
        thumbnail: None,
    }];
    AgySaid {
        images,
        ..said(id, "")
    }
}

fn turn(id: &str, text: &str) -> AgyTurn {
    let item = ChatItem {
        id: id.to_owned(),
        order: 1,
        at: Timestamp::UNIX_EPOCH,
        body: ItemBody::User {
            text: text.to_owned(),
            images: Vec::new(),
            text_total: None,
            from_queue: false,
            is_automatic: false,
            is_report: false,
            reference: None,
        },
        fallback: None,
    };
    AgyTurn {
        items: vec![item],
        ..AgyTurn::default()
    }
}

fn texts(past: &AgyPast) -> Vec<String> {
    let items = past.turns.iter().flat_map(|turn| &turn.items);
    let texts = items.map(|item| match &item.body {
        ItemBody::User { text, .. } => text.clone(),
        other => panic!("nothing else was kept: {other:?}"),
    });
    texts.collect()
}

fn keeper(account: &TempDir, conversation: Option<&str>) -> Keeper {
    let known = conversation.map(|name| known(account.path(), name));
    let account = account.path().to_owned();
    Keeper::new(account, conversation, known.unwrap_or_default())
}

fn file(account: &TempDir, conversation: &str, name: &str) -> PathBuf {
    folder_of(account.path(), conversation).unwrap().join(name)
}

#[tokio::test]
async fn a_message_is_kept_once_however_often_it_comes() {
    let account = TempDir::new().unwrap();
    let keeper = keeper(&account, None);
    keeper.name(ONE, "/home/me/app").await;
    keeper.say(vec![said("a", "1"), said("b", "2")]).await;
    keeper.say(vec![said("a", "3")]).await;
    let kept = known(account.path(), ONE);
    assert_eq!(kept.said, [said("a", "3"), said("b", "2")]);
    assert_eq!(kept.cwd.as_deref(), Some("/home/me/app"));
    assert_eq!(known(account.path(), OTHER), Known::default());
}

#[tokio::test]
async fn what_was_said_before_it_had_a_name_goes_under_it() {
    let account = TempDir::new().unwrap();
    let keeper = keeper(&account, None);
    keeper.say(vec![said("a", "1")]).await;
    assert!(!account.path().join(FOLDER).exists());
    keeper.name(ONE, "/home/me/app").await;
    assert_eq!(known(account.path(), ONE).said, [said("a", "1")]);
    // `agy` had forgotten it, and names another.
    keeper.name(OTHER, "/home/me/app").await;
    keeper.say(vec![said("b", "2")]).await;
    assert_eq!(
        known(account.path(), OTHER).said,
        [said("a", "1"), said("b", "2")]
    );
    assert!(!file(&account, ONE, SAID).exists());
}

/// The model's words come in pieces, and each piece alone had nothing of a key in it.
#[tokio::test]
async fn a_key_in_what_was_cut_short_is_not_kept() {
    let account = TempDir::new().unwrap();
    let keeper = keeper(&account, None);
    keeper.name(ONE, "/home/me/app").await;
    let key = format!("AIza{}", "Fake-".repeat(7));
    let with = |words: &str| AgySaid {
        cut: Some(AgyCut {
            step: "step-3".to_owned(),
            after: None,
            thought: format!("is it {words}"),
            text: format!("it was {words}"),
        }),
        ..said("a", "1")
    };
    keeper.say(vec![said("a", "1")]).await;
    keeper.saying(with(&key)).await;
    assert_eq!(known(account.path(), ONE).said, [with("•••")]);
    keeper.say(vec![with(&key)]).await;
    std::fs::remove_file(file(&account, ONE, SAYING)).unwrap();
    assert_eq!(known(account.path(), ONE).said, [with("•••")]);
}

/// Also as part of an answer that is told whole. What the person said themselves stays as it is.
#[tokio::test]
async fn a_key_in_what_the_model_said_is_not_in_the_past() {
    let account = TempDir::new().unwrap();
    let keeper = keeper(&account, None);
    keeper.name(ONE, "/home/me/app").await;
    let key = format!("AIza{}", "Fake-".repeat(7));
    let with = |words: &str| {
        let body = |kind: &str, text: String| json!({ "kind": kind, "text": text });
        let long = format!("{}{words} {}", "a ".repeat(100), "b ".repeat(200_000));
        let mut asked = turn("a", &format!("mine is {key}"));
        let model = [
            ("b", body("thinking", format!("is it {words}"))),
            ("c", body("assistant", format!("it is {words}"))),
            ("d", body("assistant", long.clone())),
        ];
        for (id, body) in model {
            let item = json!({ "id": id, "order": 1, "at": "2026-01-02T03:04:05Z", "body": body });
            asked.items.push(serde_json::from_value(item).unwrap());
        }
        asked.texts.insert("d".to_owned(), long);
        asked
    };
    let is_hidden = || {
        let past = past(account.path(), ONE).unwrap();
        let mut expected = with("•••");
        expected.hide_in_answers(str::to_owned);
        assert_eq!(past.turns, [expected]);
        let file = std::fs::read_to_string(file(&account, ONE, PAST)).unwrap();
        assert_eq!(file.matches(&key).count(), 1, "what the person said");
    };
    keeper.add(vec![with(&key)]).await;
    is_hidden();
    let turns = vec![with(&key)];
    keeper.begin(AgyPast { turns }).await;
    is_hidden();
}

/// A daemon that was killed in the midst of writing left these.
#[tokio::test]
async fn what_was_left_half_made_goes() {
    let account = TempDir::new().unwrap();
    keeper(&account, None).name(ONE, "/home/me/app").await;
    let images = file(&account, ONE, IMAGES);
    std::fs::create_dir_all(&images).unwrap();
    let old = [file(&account, ONE, ".new-old"), images.join(".new-old")];
    let new = [file(&account, ONE, ".new-new"), images.join("img-1")];
    for path in old.iter().chain(&new) {
        std::fs::write(path, "half").unwrap();
        let file = std::fs::File::options().append(true).open(path).unwrap();
        let before = std::time::SystemTime::now() - HALF_MADE_FOR * 2;
        if !path.ends_with(".new-new") {
            file.set_modified(before).unwrap();
        }
    }
    let keeper = keeper(&account, Some(ONE));
    keeper.say(vec![said("a", "1")]).await;
    assert!(old.iter().all(|path| !path.exists()));
    assert!(
        new.iter().all(|path| path.exists()),
        "one may be written now, the other is whole"
    );
}

/// The computer went off in the middle of a line.
#[tokio::test]
async fn a_line_that_was_cut_short_spoils_no_other() {
    let account = TempDir::new().unwrap();
    let keeper = keeper(&account, None);
    keeper.name(ONE, "/home/me/app").await;
    keeper.say(vec![said("a", "1")]).await;
    keeper
        .begin(AgyPast {
            turns: vec![turn("x", "One.")],
        })
        .await;
    for name in [SAID, PAST] {
        let mut file = std::fs::OpenOptions::new();
        let mut file = file
            .append(true)
            .open(self::file(&account, ONE, name))
            .unwrap();
        file.write_all(br#"{"said":{"id":"cut","at":"2026-0"#)
            .unwrap();
    }
    assert_eq!(known(account.path(), ONE).said, [said("a", "1")]);
    assert_eq!(texts(&past(account.path(), ONE).unwrap()), ["One."]);
    // Whoever goes on with it writes a whole file again.
    let keeper = self::keeper(&account, Some(ONE));
    keeper.say(vec![said("b", "2")]).await;
    keeper.add(vec![turn("y", "Two.")]).await;
    assert_eq!(
        known(account.path(), ONE).said,
        [said("a", "1"), said("b", "2")]
    );
    assert_eq!(texts(&past(account.path(), ONE).unwrap()), ["One.", "Two."]);
    let whole = std::fs::read_to_string(self::file(&account, ONE, SAID)).unwrap();
    assert!(!whole.contains("cut"));
}

#[tokio::test]
async fn a_turn_that_changed_stands_in_its_own_place() {
    let account = TempDir::new().unwrap();
    let keeper = keeper(&account, None);
    keeper.name(ONE, "/home/me/app").await;
    keeper
        .begin(AgyPast {
            turns: vec![turn("x", "One."), turn("y", "Two.")],
        })
        .await;
    keeper.add(vec![turn("z", "Three.")]).await;
    keeper.add(vec![turn("x", "One, longer.")]).await;
    let mut change = turn("y", "Two, changed.");
    change.is_change = true;
    keeper.add(vec![change]).await;
    let past = past(account.path(), ONE).unwrap();
    assert_eq!(texts(&past), ["One, longer.", "Two, changed.", "Three."]);
}

/// Every message changes as its turn goes on: the file does not grow with that for ever.
#[tokio::test]
async fn a_file_that_holds_far_more_than_counts_is_made_anew() {
    let account = TempDir::new().unwrap();
    let keeper = keeper(&account, None);
    keeper.name(ONE, "/home/me/app").await;
    let long = "x".repeat(200 * 1024);
    for _ in 0..20 {
        keeper.say(vec![said("a", &long)]).await;
        keeper.add(vec![turn("x", &long)]).await;
    }
    for name in [SAID, PAST] {
        let size = std::fs::metadata(file(&account, ONE, name)).unwrap().len();
        assert!(size < 2 * 1024 * 1024, "{name}: {size}");
    }
    assert_eq!(known(account.path(), ONE).said.len(), 1);
    assert_eq!(past(account.path(), ONE).unwrap().turns.len(), 1);
}

/// Such as one on a full disk.
#[tokio::test]
async fn a_write_that_failed_is_made_up_for_by_the_next() {
    let account = TempDir::new().unwrap();
    let keeper = keeper(&account, None);
    keeper.name(ONE, "/home/me/app").await;
    let path = file(&account, ONE, SAID);
    std::fs::remove_file(&path).unwrap();
    std::fs::create_dir(&path).unwrap();
    keeper.say(vec![said("a", "1")]).await;
    std::fs::remove_dir(&path).unwrap();
    keeper.say(vec![said("b", "2")]).await;
    assert_eq!(
        known(account.path(), ONE).said,
        [said("a", "1"), said("b", "2")]
    );
}

#[tokio::test]
async fn nothing_brings_back_the_folder_of_a_deleted_account() {
    let account = TempDir::new().unwrap();
    let keeper = keeper(&account, None);
    let folder = account.path().to_owned();
    account.close().unwrap();
    keeper.name(ONE, "/home/me/app").await;
    keeper.say(vec![said("a", "1")]).await;
    assert!(!folder.exists());
}

#[tokio::test]
async fn a_fork_has_the_pictures_it_begins_with() {
    let account = TempDir::new().unwrap();
    let origin = keeper(&account, None);
    origin.name(ONE, "/home/me/app").await;
    origin
        .say(vec![with_image("a", "img-1"), with_image("b", "img-2")])
        .await;
    origin.picture("img-1".to_owned(), b"one".to_vec()).await;
    origin.picture("img-2".to_owned(), b"two".to_vec()).await;
    let fork = keeper(&account, None).made_from(ONE);
    fork.name(OTHER, "/home/me/app").await;
    // Up to the second, which is left out.
    fork.say(vec![with_image("a", "img-1"), with_image("c", "img-3")])
        .await;
    remove(account.path(), ONE).unwrap();
    let image = |name| image(account.path(), OTHER, name);
    assert_eq!(image("img-1").as_deref(), Some(&b"one"[..]));
    assert_eq!((image("img-2"), image("img-3")), (None, None));
    assert_eq!(known(account.path(), OTHER).said.len(), 2);
}

#[test]
fn no_name_leads_out_of_the_folder() {
    let account = Path::new("/data/instances/1");
    for name in [
        "",
        "..",
        "../../x",
        "0f4e2c1a",
        "0F4E2C1A-7B3D-4E5F-8A9B-1C2D3E4F5A6B/..",
    ] {
        assert_eq!(folder_of(account, name), None, "{name}");
        assert_eq!(image_in(account, &format!("{name}/x")), None);
    }
    assert_eq!(image_in(account, ".."), None);
    let same = folder_of(account, &ONE.to_ascii_uppercase());
    assert_eq!(same, folder_of(account, ONE));
}

#[tokio::test]
async fn one_that_was_deleted_leaves_nothing() {
    let account = TempDir::new().unwrap();
    for name in [ONE, OTHER] {
        let keeper = keeper(&account, None);
        keeper.name(name, "/home/me/app").await;
        keeper.picture("img-1".to_owned(), b"one".to_vec()).await;
    }
    remove(account.path(), ONE).unwrap();
    assert_eq!(known(account.path(), ONE), Known::default());
    assert!(known(account.path(), OTHER).cwd.is_some());
    remove_all(account.path()).unwrap();
    remove_all(account.path()).unwrap();
    assert!(!account.path().join(FOLDER).exists());
}

#[cfg(unix)]
#[tokio::test]
async fn it_is_for_the_person_alone_and_no_link_is_followed() {
    use std::os::unix::fs::PermissionsExt;

    let account = TempDir::new().unwrap();
    let keeper = keeper(&account, None);
    keeper.name(ONE, "/home/me/app").await;
    keeper.picture("img-1".to_owned(), b"one".to_vec()).await;
    keeper
        .begin(AgyPast {
            turns: vec![turn("x", "One.")],
        })
        .await;
    let folder = folder_of(account.path(), ONE).unwrap();
    let mode = |path: &Path| std::fs::metadata(path).unwrap().permissions().mode() & 0o777;
    let folders = [folder.parent().unwrap(), &folder, &folder.join(IMAGES)];
    assert_eq!(folders.map(mode), [0o700; 3]);
    let files = [SAID, PAST, "images/img-1"].map(|name| folder.join(name));
    assert_eq!(files.each_ref().map(|path| mode(path)), [0o600; 3]);
    let secret = account.path().join("secret");
    std::fs::write(&secret, "secret").unwrap();
    std::os::unix::fs::symlink(&secret, folder.join(IMAGES).join("img-2")).unwrap();
    assert_eq!(image(account.path(), ONE, "img-2"), None);
}
