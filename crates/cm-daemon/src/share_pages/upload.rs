//! Sending a packed page and making a page of it: the zip in chunks, resuming where the server
//! says it is, then the request that creates the page or replaces its content. Each chunk is
//! tried again a few times while the server can't be reached; an upload that ends unused is
//! dropped so it does not count against the person's unfinished uploads.

use std::time::Duration;

use super::pack::Bundle;
use super::server::{Change, NewPage, Page, Server};
use crate::auth::Refusal;
use cm_proto::ErrorCode;

/// The most sent in one request; the server takes up to 4 MiB.
const CHUNK_BYTES: u64 = 2 * 1024 * 1024;
const ATTEMPTS: u32 = 3;
const RETRY_AFTER: Duration = Duration::from_secs(1);
/// Rounds of sending and finishing before giving up.
const ROUNDS: usize = 3;

/// What the upload becomes.
pub(crate) enum Finish {
    Create(NewPage),
    Change { id: String, change: Change },
}

/// Uploads `bundle` and finishes with it.
pub(crate) async fn deliver(
    server: &dyn Server,
    bundle: &Bundle,
    finish: Finish,
) -> Result<Page, Refusal> {
    let size = bundle.zip.len() as u64;
    let mut upload = server.start_upload(size, &bundle.sha256).await?;
    let mut received = upload.received_bytes.min(size);
    let chunk = match upload.max_chunk_bytes {
        0 => CHUNK_BYTES,
        limit => limit.min(CHUNK_BYTES),
    };
    for round in 0..ROUNDS {
        if let Err(refusal) = send(server, &upload.id, bundle, &mut received, chunk).await {
            server.drop_upload(&upload.id).await;
            return Err(refusal);
        }
        let finished = match &finish {
            Finish::Create(page) => {
                let page = NewPage {
                    upload_id: upload.id.clone(),
                    ..page.clone()
                };
                server.create(&page).await
            }
            Finish::Change { id, change } => {
                let change = Change {
                    upload_id: Some(upload.id.clone()),
                    ..change.clone()
                };
                server.change(id, &change).await
            }
        };
        match finished {
            Ok(page) => return Ok(page),
            Err(refusal) if refusal.is("conflict") && round + 1 < ROUNDS => {
                match refusal.param("reason") {
                    Some("incomplete") => {
                        received = received_param(&refusal).unwrap_or(0).min(size);
                    }
                    // The zip arrived damaged and the server dropped it: send it again.
                    Some("checksum") => {
                        upload = server.start_upload(size, &bundle.sha256).await?;
                        received = upload.received_bytes.min(size);
                    }
                    _ => {
                        server.drop_upload(&upload.id).await;
                        return Err(refusal);
                    }
                }
            }
            Err(refusal) => {
                // The server keeps an upload a refused page did not use; the person's limit
                // of unfinished uploads must not fill with them.
                server.drop_upload(&upload.id).await;
                return Err(refusal);
            }
        }
    }
    server.drop_upload(&upload.id).await;
    Err(super::server::local(cm_proto::ApiError::internal(
        "the share server kept refusing the page's upload",
    )))
}

async fn send(
    server: &dyn Server,
    upload: &str,
    bundle: &Bundle,
    received: &mut u64,
    chunk: u64,
) -> Result<(), Refusal> {
    let size = bundle.zip.len() as u64;
    let mut stalls = 0;
    while *received < size {
        let offset = *received;
        let end = (offset + chunk).min(size);
        let bytes = bundle.zip[to_index(offset)..to_index(end)].to_vec();
        *received = match attempt(server, upload, offset, bytes).await {
            Ok(received) => received,
            Err(refusal) if refusal.is("conflict") && refusal.param("reason") == Some("offset") => {
                received_param(&refusal).ok_or_else(|| refusal.clone())?
            }
            Err(refusal) => return Err(refusal),
        };
        stalls = if *received > offset { 0 } else { stalls + 1 };
        if *received > size || stalls >= ATTEMPTS {
            return Err(super::server::local(cm_proto::ApiError::internal(
                "the share server's answer was not understood",
            )));
        }
    }
    Ok(())
}

async fn attempt(
    server: &dyn Server,
    upload: &str,
    offset: u64,
    bytes: Vec<u8>,
) -> Result<u64, Refusal> {
    let mut wait = RETRY_AFTER;
    let mut remaining = ATTEMPTS;
    loop {
        remaining -= 1;
        match server.send_chunk(upload, offset, bytes.clone()).await {
            Err(refusal) if remaining > 0 && is_worth_retrying(&refusal) => {
                tokio::time::sleep(wait).await;
                wait *= 2;
            }
            other => return other,
        }
    }
}

/// The server couldn't be reached, or an earlier try of this chunk (whose answer was lost) is
/// still arriving there.
fn is_worth_retrying(refusal: &Refusal) -> bool {
    let is_unreachable =
        refusal.code.is_none() && refusal.error.code == ErrorCode::ServerUnreachable;
    let is_busy = refusal.is("conflict") && refusal.param("reason") == Some("busy");
    is_unreachable || is_busy
}

fn received_param(refusal: &Refusal) -> Option<u64> {
    refusal
        .param("received")
        .or_else(|| refusal.param("receivedBytes"))
        .and_then(|value| value.parse().ok())
}

fn to_index(offset: u64) -> usize {
    usize::try_from(offset).unwrap_or(usize::MAX)
}

#[cfg(test)]
mod tests {
    use std::io::{Cursor, Read};

    use super::*;
    use crate::share_pages::collect::File;
    use crate::share_pages::pack;
    use crate::share_pages::stand_in::{Fault, StandIn};

    fn bundle() -> Bundle {
        // Random bytes stored as a PNG do not shrink, so the zip spans several chunks.
        let mut picture = b"\x89PNG\r\n\x1a\n".to_vec();
        let mut noise = vec![0_u8; 5000];
        getrandom::fill(&mut noise).unwrap();
        picture.extend_from_slice(&noise);
        pack::pack(vec![
            File {
                path: "index.html".into(),
                bytes: b"<img src=p.png>".to_vec(),
            },
            File {
                path: "p.png".into(),
                bytes: picture,
            },
        ])
        .unwrap()
    }

    fn create() -> Finish {
        Finish::Create(NewPage {
            upload_id: String::new(),
            title: "Demo".into(),
            expires_at: None,
            account: None,
        })
    }

    fn names(zip: &[u8]) -> Vec<String> {
        let mut archive = zip::ZipArchive::new(Cursor::new(zip)).unwrap();
        (0..archive.len())
            .map(|index| {
                let mut entry = archive.by_index(index).unwrap();
                let mut bytes = Vec::new();
                entry.read_to_end(&mut bytes).unwrap();
                entry.name().unwrap().into_owned()
            })
            .collect()
    }

    #[tokio::test]
    async fn sends_in_chunks_and_makes_the_page() {
        let server = StandIn::new(1000);
        let bundle = bundle();
        let page = deliver(&server, &bundle, create()).await.unwrap();
        assert_eq!(page.title, "Demo");
        let pages = server.pages();
        assert_eq!(pages[0].1, bundle.zip);
        assert_eq!(names(&pages[0].1), ["index.html", "p.png"]);
        let (kept, started, chunks) = server.counts();
        assert_eq!((kept, started), (0, 1));
        assert_eq!(chunks, bundle.zip.len().div_ceil(1000));
    }

    #[tokio::test(start_paused = true)]
    async fn a_lost_answer_resumes_where_the_server_is() {
        let server = StandIn::new(1000);
        server.fail(Fault::LoseChunkAnswer);
        let bundle = bundle();
        deliver(&server, &bundle, create()).await.unwrap();
        assert_eq!(server.pages()[0].1, bundle.zip);
        let (_, started, chunks) = server.counts();
        assert_eq!(started, 1);
        // The lost one, its retry told the offset, then the rest.
        assert_eq!(chunks, bundle.zip.len().div_ceil(1000) + 1);
    }

    #[tokio::test(start_paused = true)]
    async fn a_chunk_still_arriving_is_waited_for() {
        let server = StandIn::new(1000);
        server.fail(Fault::Busy);
        let bundle = bundle();
        deliver(&server, &bundle, create()).await.unwrap();
        assert_eq!(server.pages()[0].1, bundle.zip);
        assert_eq!(server.counts().2, bundle.zip.len().div_ceil(1000) + 1);
    }

    #[tokio::test]
    async fn a_damaged_upload_is_sent_once_more() {
        let server = StandIn::new(64 * 1024);
        server.fail(Fault::Checksum);
        let bundle = bundle();
        deliver(&server, &bundle, create()).await.unwrap();
        assert_eq!(server.pages()[0].1, bundle.zip);
        assert_eq!(server.counts().1, 2);
    }

    #[tokio::test]
    async fn a_refused_page_drops_its_upload() {
        let server = StandIn::new(64 * 1024);
        server.fail(Fault::Refuse(
            "page_quota_exceeded",
            vec![("limit", "100".into())],
        ));
        let refused = deliver(&server, &bundle(), create()).await.unwrap_err();
        assert!(refused.is("page_quota_exceeded"));
        assert_eq!(server.counts().0, 0, "nothing left unfinished");
        assert!(server.pages().is_empty());
    }
}
