//! The image store's rules: an id for one message, parts that make an image once whole.

use base64::Engine;
use base64::engine::general_purpose::STANDARD;
use cm_proto::chat::{ImageType, InstanceId};

use super::Images;

const PNG: &[u8] = b"\x89PNG\r\n\x1a\n0123456789";

fn instance() -> InstanceId {
    "0194e3a0-0000-7000-8000-000000000001".parse().unwrap()
}

fn other_instance() -> InstanceId {
    "0194e3a0-0000-7000-8000-000000000002".parse().unwrap()
}

#[test]
fn an_id_is_good_for_one_message() {
    let images = Images::default();
    let added = images
        .add(instance(), &STANDARD.encode(PNG), None, None, None)
        .unwrap();
    assert_eq!(added.image.media_type, ImageType::Png);
    let ids = vec![added.id.clone()];
    assert_eq!(images.take(instance(), &ids).unwrap().len(), 1);
    assert!(images.take(instance(), &ids).is_err(), "used once");
    assert_eq!(images.put_back(instance(), &ids).len(), 1);
    assert!(images.take(instance(), &ids).is_ok(), "good again");
    assert!(
        images
            .add(other_instance(), "bm90IGFuIGltYWdl", None, None, None)
            .is_err()
    );
}

#[test]
fn an_image_a_message_gave_back_can_still_be_had() {
    let images = Images::default();
    let id = images.hold(instance(), PNG.to_vec()).unwrap();
    let ids = std::slice::from_ref(&id);
    images.take(instance(), ids).unwrap();
    assert_eq!(images.put_back(instance(), ids).len(), 1);
    let (media_type, bytes) = images.delivered_bytes(instance(), &id).unwrap();
    assert_eq!((media_type, bytes.as_slice()), (ImageType::Png, PNG));
    assert!(images.take(instance(), ids).is_ok(), "read, not taken");
}

#[test]
fn an_image_is_had_by_its_own_account_alone() {
    let images = Images::default();
    let id = images.hold(instance(), PNG.to_vec()).unwrap();
    let ids = std::slice::from_ref(&id);
    images.take(instance(), ids).unwrap();
    assert!(images.delivered_bytes(instance(), &id).is_some());
    assert!(images.delivered_bytes(other_instance(), &id).is_none());
    assert_eq!(images.put_back(instance(), ids).len(), 1);
    assert!(images.delivered_bytes(other_instance(), &id).is_none());
}

#[test]
fn parts_make_an_image_only_once_whole() {
    let images = Images::default();
    let total = Some(PNG.len() as u32);
    let first = images
        .add(
            instance(),
            &STANDARD.encode(&PNG[..10]),
            None,
            Some(0),
            total,
        )
        .unwrap();
    assert_eq!(first.next, Some(10));
    assert!(
        images
            .take(instance(), std::slice::from_ref(&first.id))
            .is_err()
    );
    let wrong = images.add(
        instance(),
        &STANDARD.encode(&PNG[10..]),
        Some(&first.id),
        Some(4),
        total,
    );
    assert!(wrong.is_err(), "parts come in order");
    let last = images
        .add(
            instance(),
            &STANDARD.encode(&PNG[10..]),
            Some(&first.id),
            Some(10),
            total,
        )
        .unwrap();
    assert_eq!((last.next, last.image.media_type), (None, ImageType::Png));
    assert_eq!(last.id, first.id);
    assert!(images.take(instance(), &[last.id]).is_ok());
}
