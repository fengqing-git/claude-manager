//! A saved message's images, by the id its item lists them under.
#![allow(clippy::unwrap_used)]

mod common;

use std::path::Path;

use cm_chat_proto::limits::IMAGE_CHUNK_BYTES;
use cm_chat_proto::{ImageType, ItemBody};
use cm_conversations::history::{History, HistoryError};
use common::*;
use pretty_assertions::assert_eq;
use serde_json::json;

const REF: &str = "a1b2c3d4-0000-4000-8000-000000000000";

/// A message with one image, after another message that names it in passing.
fn image_message(folder: &Path, media: &str, data: &str, kind: &str) {
    let source = json!({"type": kind, "media_type": media, "data": data});
    write(
        folder,
        &[
            user(
                "11111111-0000-4000-8000-000000000000",
                None,
                json!(format!("mentions {REF} in passing")),
            ),
            user(
                REF,
                Some("11111111-0000-4000-8000-000000000000"),
                json!([text_block("see"), {"type": "image", "source": source}]),
            ),
        ],
        b"",
    );
}

fn whole(history: &mut History, id: &str) -> Result<(ImageType, String), HistoryError> {
    let mut data = String::new();
    let mut offset = 0;
    loop {
        let piece = history.image(id, offset)?;
        data.push_str(&piece.data);
        match piece.next {
            Some(next) => offset = next,
            None => return Ok((piece.media_type, data)),
        }
    }
}

#[test]
fn reads_an_image_of_a_saved_message() {
    let mut history = open(&fixture("image_saved"));
    let page = history.page(None, None).unwrap();
    // Neither message has a parent there: the newest is the conversation's line.
    assert_eq!(texts(&page.items), ["see"]);
    let ItemBody::User { images, .. } = &page.items[0].body else {
        panic!("a message");
    };
    assert_eq!(images.len(), 1);
    let image = &images[0];
    assert_eq!(
        (image.id.as_str(), image.media_type, image.bytes),
        (&*format!("i-{REF}-0"), ImageType::Png, 70)
    );
    // Small enough to be its own preview.
    assert_eq!(image.thumbnail.as_deref(), Some(PNG));
    assert_eq!(
        whole(&mut history, &image.id).unwrap(),
        (ImageType::Png, PNG.to_owned())
    );
}

#[test]
fn reads_an_image_of_what_was_said_while_claude_worked() {
    let mut history = open(&fixture("said_while_working"));
    let page = history.page(None, None).unwrap();
    let Some(ItemBody::User { images, .. }) = page.items.last().map(|item| &item.body) else {
        panic!("a message");
    };
    assert_eq!(images.len(), 1);
    assert_eq!(
        whole(&mut history, &images[0].id).unwrap(),
        (ImageType::Png, PNG.to_owned())
    );
}

#[test]
fn refuses_images_it_should_not_pass_on() {
    let scratch = scratch();
    for (media, data, kind) in [
        ("image/svg+xml", PNG, "base64"),
        ("text/html", PNG, "base64"),
        ("image/png", PNG, "url"),
        ("image/png", "not base64!", "base64"),
        ("image/png", "", "base64"),
        ("image/png", "QUJD\"><script>", "base64"),
        // Base64, but of no image: the bytes say what it is, whatever the label.
        ("image/png", "QUJD", "base64"),
    ] {
        image_message(scratch.path(), media, data, kind);
        let mut history = open(scratch.path());
        let page = history.page(None, None).unwrap();
        let ItemBody::User { images, .. } = &page.items[1].body else {
            panic!("a message");
        };
        assert_eq!(
            (images[0].media_type, images[0].bytes),
            (ImageType::Unknown, 0),
            "{media} {data}"
        );
        assert!(matches!(
            whole(&mut history, &images[0].id),
            Err(HistoryError::UnusableImage)
        ));
    }
    let too_big = format!("iVBORw0KGgo{}", "A".repeat(8 * 1024 * 1024 / 3 * 4 + 4));
    image_message(scratch.path(), "image/png", &too_big, "base64");
    let mut history = open(scratch.path());
    assert!(matches!(
        whole(&mut history, &format!("i-{REF}-0")),
        Err(HistoryError::UnusableImage)
    ));
}

#[test]
fn refuses_bad_image_requests() {
    let scratch = scratch();
    image_message(scratch.path(), "image/png", PNG, "base64");
    let mut history = open(scratch.path());
    for bad in [
        format!("i-{REF}-5"),
        format!("i-{REF}--1"),
        format!("i-{REF}-x"),
        format!("i-{REF}-100"),
        format!("u-{REF}"),
        "i-../x-0".to_owned(),
        "i-a1b2c3d4-0000-4000-8000-00000000ffff-0".to_owned(),
        "i@0-0".to_owned(),
        String::new(),
    ] {
        assert!(
            matches!(history.image(&bad, 0), Err(HistoryError::NoImage)),
            "{bad}"
        );
    }
    assert!(matches!(
        history.image(&format!("i-{REF}-0"), 1),
        Err(HistoryError::BadOffset)
    ));
    // An image of a message a rewind left behind is not the conversation's.
    append(
        scratch.path(),
        &[user(
            "again",
            Some("11111111-0000-4000-8000-000000000000"),
            json!("again"),
        )],
    );
    assert!(matches!(
        history.image(&format!("i-{REF}-0"), 0),
        Err(HistoryError::NoImage)
    ));
}

#[test]
fn big_images_come_in_pieces_the_wire_can_carry() {
    let scratch = scratch();
    let data = format!(
        "iVBORw0KGgo{}",
        "A".repeat(IMAGE_CHUNK_BYTES / 3 * 4 * 2 + 1)
    );
    image_message(scratch.path(), "image/png", &data, "base64");
    let mut history = open(scratch.path());
    let mut pieces = 0;
    let mut offset = 0;
    let mut joined = String::new();
    loop {
        let piece = history.image(&format!("i-{REF}-0"), offset).unwrap();
        assert!(piece.data.len() <= IMAGE_CHUNK_BYTES / 3 * 4 + 4);
        joined.push_str(&piece.data);
        pieces += 1;
        match piece.next {
            Some(next) => offset = next,
            None => break,
        }
    }
    assert_eq!(pieces, 3);
    assert!(joined.starts_with(&data) && joined.len() - data.len() < 4);
    // Too big to be its own preview.
    let page = history.page(None, None).unwrap();
    let ItemBody::User { images, .. } = &page.items[1].body else {
        panic!("a message");
    };
    assert_eq!(images[0].thumbnail, None);
}
