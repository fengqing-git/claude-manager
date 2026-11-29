//! The bridge role: whole lines numbered from 1, cut anywhere by reads, kept on disk past
//! where the oldest are set aside, and a line too long replaced by the bridge's own notice.

use cm_proto::ChatHostRole;

use crate::support::{Held, contains, output_until, watch};

fn lines(bytes: &[u8]) -> Vec<String> {
    String::from_utf8_lossy(bytes)
        .split_inclusive('\n')
        .map(str::to_owned)
        .collect()
}

#[tokio::test]
async fn lines_cut_across_reads_come_whole_and_numbered() {
    let held = Held::start().await;
    let host = held.create().await;
    let program = [
        "sh",
        "-c",
        r#"printf '{"n":'; sleep 0.3; printf '1}\n{"n":2}\n'; head -c 1100000 /dev/zero | tr '\0' x; echo; printf '{"n":4}\n'; exec sleep 60"#,
    ];
    let mut first = held
        .start_role(&host.id, ChatHostRole::Bridge, held.program(&program, None))
        .await;
    let live = output_until(&mut first, |bytes| contains(bytes, r#"{"n":4}"#)).await;
    let expected = [
        "{\"n\":1}\n".to_owned(),
        "{\"n\":2}\n".to_owned(),
        "{\"type\": \"dropped\", \"bytes\": 1100000}\n".to_owned(),
        "{\"n\":4}\n".to_owned(),
    ];
    assert_eq!(lines(&live), expected);
    drop(first);

    let kept = held
        .until(&host.id, |host| {
            host.bridge
                .as_ref()
                .is_some_and(|bridge| !bridge.has_viewer)
        })
        .await
        .bridge
        .unwrap();
    assert_eq!((kept.first, kept.next, kept.size), (1, 5, None));

    let mut again = held
        .attach(&host.id, ChatHostRole::Bridge, Some(2))
        .await
        .unwrap();
    let watched = watch(&mut again, |_| true).await;
    let replay = watched.replay.unwrap();
    assert_eq!((replay.from, replay.next, replay.snapshot), (3, 5, 0));
    assert_eq!(lines(&watched.replayed()), expected[2..]);
    assert_eq!(watched.live, Some(5));
    drop(again);

    let mut afresh = held
        .attach(&host.id, ChatHostRole::Bridge, None)
        .await
        .unwrap();
    let watched = watch(&mut afresh, |_| true).await;
    assert_eq!(watched.replay.unwrap().from, 1);
    assert_eq!(lines(&watched.replayed()), expected);
    held.stop().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn the_oldest_lines_are_set_aside_and_replays_say_where_they_start() {
    let held = Held::start().await;
    let host = held.create().await;
    let line = format!("{{\"type\":\"filler\",\"text\":\"{}\"}}", "x".repeat(100));
    let script = format!("yes '{line}' | head -n 320000; exec sleep 60");
    let program = ["sh", "-c", script.as_str()];
    let first = held
        .start_role(&host.id, ChatHostRole::Bridge, held.program(&program, None))
        .await;
    drop(first);

    let kept = held
        .until(&host.id, |host| {
            host.bridge
                .as_ref()
                .is_some_and(|bridge| bridge.next == 320_001)
        })
        .await
        .bridge
        .unwrap();
    assert!(
        kept.first > 1,
        "the oldest file was set aside twice: {kept:?}"
    );

    let mut again = held
        .attach(&host.id, ChatHostRole::Bridge, Some(0))
        .await
        .unwrap();
    let watched = watch(&mut again, |_| true).await;
    let replay = watched.replay.unwrap();
    assert_eq!((replay.from, replay.next), (kept.first, 320_001));
    let replayed = watched.replayed();
    let count = replayed.iter().filter(|byte| **byte == b'\n').count() as u64;
    assert_eq!(count, 320_001 - kept.first);
    assert!(
        lines(&replayed)
            .iter()
            .all(|replayed| *replayed == format!("{line}\n"))
    );
    held.stop().await;
}
