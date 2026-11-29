use std::time::Duration;

use pretty_assertions::assert_eq;

use super::*;
use crate::api::upload::{OutgoingImage, running_hash};

fn account() -> InstanceId {
    "0194e3a0-0000-7000-8000-000000000001".parse().unwrap()
}

fn png(len: usize) -> Vec<u8> {
    let mut bytes = b"\x89PNG\r\n\x1a\n".to_vec();
    bytes.extend((0..len - 8).map(|index| (index % 251) as u8));
    bytes
}

fn image(len: usize) -> OutgoingImage {
    OutgoingImage::new(account(), ImageType::Png, png(len)).unwrap()
}

fn begin(uploads: &mut Uploads, image: &OutgoingImage, now: Instant) -> ImageUpload {
    uploads.begin(&image.begin(), now).unwrap()
}

#[test]
fn an_image_goes_up_in_parts_and_comes_out_whole() {
    let now = Instant::now();
    let mut uploads = Uploads::new();
    let outgoing = image(IMAGE_PART_BYTES * 2 + 1000);
    let upload = begin(&mut uploads, &outgoing, now);
    assert_eq!(upload.part_len(), IMAGE_PART_BYTES);
    let parts: Vec<ImagePart> = outgoing.parts(&upload).collect();
    assert_eq!(parts.len(), 3);
    for (index, part) in parts.iter().enumerate() {
        let received = uploads.part(part, now).unwrap().received;
        let expected = (IMAGE_PART_BYTES * (index + 1)).min(IMAGE_PART_BYTES * 2 + 1000);
        assert_eq!(received as usize, expected);
    }
    assert_eq!(
        parts[2].sha256,
        running_hash(&png(IMAGE_PART_BYTES * 2 + 1000))
    );
    let finished = uploads.finish(&OutgoingImage::finish(&upload)).unwrap();
    assert_eq!(finished.bytes, png(IMAGE_PART_BYTES * 2 + 1000));
    assert_eq!(finished.account, account());
    assert!(uploads.is_empty());
}

#[test]
fn a_part_out_of_place_says_where_the_upload_stands() {
    let now = Instant::now();
    let mut uploads = Uploads::new();
    let outgoing = image(IMAGE_PART_BYTES + 10);
    let upload = begin(&mut uploads, &outgoing, now);
    let parts: Vec<ImagePart> = outgoing.parts(&upload).collect();
    assert_eq!(
        uploads.part(&parts[1], now),
        Err(ApiError::UploadOffset { expected: 0 })
    );
    uploads.part(&parts[0], now).unwrap();
    assert_eq!(
        uploads.part(&parts[0], now),
        Err(ApiError::UploadOffset {
            expected: IMAGE_PART_BYTES as u32
        })
    );
    let resumed: Vec<ImagePart> = outgoing
        .parts_from(&upload, IMAGE_PART_BYTES as u32)
        .collect();
    assert_eq!(resumed, parts[1..]);
    uploads.part(&resumed[0], now).unwrap();
    assert!(uploads.finish(&OutgoingImage::finish(&upload)).is_ok());
}

#[test]
fn a_part_whose_hash_does_not_match_is_not_taken_and_may_come_again() {
    let now = Instant::now();
    let mut uploads = Uploads::new();
    let outgoing = image(1000);
    let upload = begin(&mut uploads, &outgoing, now);
    let part = outgoing.parts(&upload).next().unwrap();
    let mut altered = part.clone();
    altered.sha256 = running_hash(b"something else");
    assert_eq!(uploads.part(&altered, now), Err(ApiError::UploadHash));
    let mut flipped = png(1000);
    flipped[999] ^= 1;
    let mut corrupted = part.clone();
    corrupted.data = STANDARD.encode(flipped);
    assert_eq!(uploads.part(&corrupted, now), Err(ApiError::UploadHash));
    assert_eq!(uploads.part(&part, now).unwrap().received, 1000);
}

#[test]
fn an_image_too_large_is_refused_whole_and_in_part() {
    let now = Instant::now();
    let mut uploads = Uploads::new();
    let too_large = BeginImage {
        account: account(),
        media_type: ImageType::Png,
        bytes: (MAX_IMAGE_BYTES + 1) as u32,
    };
    assert_eq!(
        uploads.begin(&too_large, now),
        Err(ApiError::too_large("bytes", MAX_IMAGE_BYTES))
    );
    let declared_small = BeginImage {
        bytes: 100,
        ..too_large
    };
    let upload = uploads.begin(&declared_small, now).unwrap();
    let longer = image(200);
    let part = longer.parts(&upload).next().unwrap();
    assert_eq!(
        uploads.part(&part, now),
        Err(ApiError::too_large("bytes", 100))
    );
    let oversized = ImagePart {
        upload: upload.upload.clone(),
        offset: 0,
        data: STANDARD.encode(vec![0; IMAGE_PART_BYTES + 1]),
        sha256: running_hash(&vec![0; IMAGE_PART_BYTES + 1]),
    };
    assert_eq!(
        uploads.part(&oversized, now),
        Err(ApiError::too_large("data", IMAGE_PART_BYTES))
    );
}

#[test]
fn an_upload_in_tiny_parts_stops_at_the_part_limit() {
    let now = Instant::now();
    let mut uploads = Uploads::new();
    let outgoing = image(MAX_IMAGE_PARTS + 8);
    let upload = begin(&mut uploads, &outgoing, now);
    let tiny = ImageUpload {
        part_bytes: 1,
        ..upload.clone()
    };
    let mut parts = outgoing.parts(&tiny);
    for _ in 0..MAX_IMAGE_PARTS {
        uploads.part(&parts.next().unwrap(), now).unwrap();
    }
    assert_eq!(
        uploads.part(&parts.next().unwrap(), now),
        Err(ApiError::too_large("parts", MAX_IMAGE_PARTS))
    );
}

#[test]
fn an_upload_left_waiting_is_abandoned() {
    let start = Instant::now();
    let mut uploads = Uploads::new();
    let outgoing = image(IMAGE_PART_BYTES + 1);
    let upload = begin(&mut uploads, &outgoing, start);
    let mut parts = outgoing.parts(&upload);
    let later = start + Duration::from_secs(30);
    uploads.part(&parts.next().unwrap(), later).unwrap();
    assert_eq!(uploads.next_deadline(), Some(later + UPLOAD_IDLE));
    assert!(
        uploads
            .expire(later + UPLOAD_IDLE - Duration::from_secs(1))
            .is_empty()
    );
    assert_eq!(
        uploads.expire(later + UPLOAD_IDLE),
        vec![upload.upload.clone()]
    );
    assert_eq!(
        uploads.part(&parts.next().unwrap(), later),
        Err(ApiError::NotFound {
            what: Missing::Upload
        })
    );
    assert_eq!(uploads.next_deadline(), None);
}

#[test]
fn a_cancelled_or_dropped_upload_is_gone_and_frees_its_place() {
    let now = Instant::now();
    let mut uploads = Uploads::new();
    let outgoing = image(100);
    let first = begin(&mut uploads, &outgoing, now);
    let second = begin(&mut uploads, &outgoing, now);
    assert_ne!(first.upload, second.upload);
    assert_eq!(
        uploads.begin(&outgoing.begin(), now),
        Err(ApiError::Busy {
            reason: BusyReason::Uploads
        })
    );
    assert!(uploads.cancel(&first.upload));
    assert!(!uploads.cancel(&first.upload));
    begin(&mut uploads, &outgoing, now);
    assert_eq!(uploads.abandon_all(), 2);
    assert!(uploads.finish(&OutgoingImage::finish(&second)).is_err());
}

#[test]
fn finishing_early_says_where_to_go_on_and_wrong_bytes_are_dropped() {
    let now = Instant::now();
    let mut uploads = Uploads::new();
    let outgoing = image(IMAGE_PART_BYTES + 1);
    let upload = begin(&mut uploads, &outgoing, now);
    let finish = OutgoingImage::finish(&upload);
    assert_eq!(
        uploads.finish(&finish),
        Err(ApiError::UploadOffset { expected: 0 })
    );
    for part in outgoing.parts(&upload) {
        uploads.part(&part, now).unwrap();
    }
    assert!(uploads.finish(&finish).is_ok());

    let declared_jpeg = BeginImage {
        media_type: ImageType::Jpeg,
        ..outgoing.begin()
    };
    let upload = uploads.begin(&declared_jpeg, now).unwrap();
    for part in outgoing.parts(&upload) {
        uploads.part(&part, now).unwrap();
    }
    let finish = OutgoingImage::finish(&upload);
    assert_eq!(uploads.finish(&finish), Err(ApiError::invalid("data")));
    assert!(uploads.is_empty());
}

#[test]
fn the_phone_refuses_what_the_computer_would() {
    assert!(OutgoingImage::new(account(), ImageType::Png, Vec::new()).is_err());
    assert!(OutgoingImage::new(account(), ImageType::Jpeg, png(100)).is_err());
    assert_eq!(
        OutgoingImage::new(account(), ImageType::Png, png(MAX_IMAGE_BYTES + 1)),
        Err(ApiError::too_large("bytes", MAX_IMAGE_BYTES))
    );
}
