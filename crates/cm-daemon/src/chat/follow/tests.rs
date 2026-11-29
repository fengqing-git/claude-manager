use std::time::Duration;

use cm_chat::conversation::Observation;
use cm_proto::TtySize;
use cm_proto::chat::PermissionModeId;

use super::*;
use crate::chat_host::fixture;

fn lines(range: std::ops::Range<u64>) -> Vec<String> {
    range.map(|number| format!("{{\"n\":{number}}}")).collect()
}

async fn read_all(
    follower: &mut LineFollower,
    host: &crate::chat_host::Host,
    until: u64,
) -> Vec<u64> {
    let mut read = Vec::new();
    loop {
        let batch = follower.read(host, until).await;
        if batch.is_empty() {
            return read;
        }
        for (number, line) in batch {
            assert_eq!(
                line,
                format!("{{\"n\":{number}}}").into_bytes(),
                "line {number}"
            );
            read.push(number);
        }
    }
}

#[tokio::test]
async fn lines_come_once_each_in_order_from_memory_or_else_from_disk() {
    let fixture = fixture::host();
    let host = &fixture.host;
    let generation = fixture::bridge(host);
    let mut follower = LineFollower::new(generation);
    fixture::print_lines(host, generation, &lines(1..4));
    assert_eq!(read_all(&mut follower, host, 4).await, [1, 2, 3]);
    assert_eq!(read_all(&mut follower, host, 4).await, Vec::<u64>::new());

    // Far behind: memory kept only the newest, the rest is read back from the log on disk.
    for chunk in 0..6 {
        let from = 4 + chunk * 1000;
        fixture::print_lines(host, generation, &lines(from..from + 1000));
    }
    let until = 6004;
    let read = read_all(&mut follower, host, until).await;
    assert_eq!(read, (4..until).collect::<Vec<_>>());
    assert_eq!(follower.lost, 0);
    assert_eq!(follower.next(), until);
}

#[tokio::test]
async fn a_bridge_of_another_session_is_not_followed() {
    let fixture = fixture::host();
    let host = &fixture.host;
    let generation = fixture::bridge(host);
    fixture::print_lines(host, generation, &lines(1..3));
    let mut other = LineFollower::new(generation + 1);
    assert!(other.read(host, 3).await.is_empty());
}

fn footer(mode: &str) -> Vec<u8> {
    let rule = "─".repeat(40);
    format!("\x1b[H\x1b[2J{rule}\r\n❯ \r\n{rule}\r\n  {mode}").into_bytes()
}

/// Reads the screen as the runner does, once the output has been quiet.
async fn read(screen: &mut ByteFollower, host: &crate::chat_host::Host) -> Vec<Observation> {
    let now = std::time::Instant::now();
    screen.follow(host, now).await;
    screen.poll(now + Duration::from_secs(1))
}

#[tokio::test]
async fn the_screen_follows_output_and_sizes_and_starts_over_when_it_fell_too_far_behind() {
    let fixture = fixture::host();
    let host = &fixture.host;
    let generation = fixture::terminal(host, 80, 24);
    let mut screen = ByteFollower::default();
    screen.begin(
        std::time::Instant::now(),
        generation,
        TtySize { cols: 80, rows: 24 },
    );
    let interest = [crate::chat::follow::ScreenFact::Mode]
        .into_iter()
        .collect();
    screen.set_interest(std::time::Instant::now(), interest);

    fixture::print(
        host,
        generation,
        &footer("⏸ plan mode on (shift+tab to cycle)"),
    );
    assert_eq!(
        read(&mut screen, host).await,
        [Observation::Mode(Some(PermissionModeId::Plan))]
    );
    fixture::resize(host, generation, 100, 30);
    fixture::print(host, generation, &footer("? for shortcuts"));
    assert_eq!(
        read(&mut screen, host).await,
        [Observation::Mode(Some(PermissionModeId::Default))]
    );
    assert_eq!(screen.rebuilds, 0);

    // More than the terminal log keeps while the runner looked away.
    let filler = "x".repeat(70) + "\r\n";
    for _ in 0..40 {
        fixture::print(host, generation, filler.repeat(1000).as_bytes());
    }
    fixture::print(
        host,
        generation,
        &footer("⏵⏵ accept edits on (shift+tab to cycle)"),
    );
    let (first, next) = fixture::terminal_kept(host);
    assert!(
        first > screen.next().unwrap(),
        "the log moved past where it stood"
    );
    assert_eq!(
        read(&mut screen, host).await,
        [Observation::Mode(Some(PermissionModeId::AcceptEdits))]
    );
    assert_eq!(screen.rebuilds, 1);
    assert_eq!(screen.next(), Some(next));
}

/// Where 50 MiB of output costs: the terminal log's keeping alone, and the runner following it.
#[tokio::test]
#[ignore = "a measurement: run with --ignored --nocapture"]
async fn measures_what_following_fifty_mib_costs() {
    const MIB: usize = 50;
    let chunk = ("x".repeat(70) + "\r\n").repeat(900);
    let rounds = MIB * 1024 * 1024 / chunk.len();
    let interest = [
        crate::chat::follow::ScreenFact::Mode,
        crate::chat::follow::ScreenFact::Dialog,
        crate::chat::follow::ScreenFact::ModelDialog,
        crate::chat::follow::ScreenFact::ImageMarkers,
    ]
    .into_iter()
    .collect();
    let mut costs = Vec::new();
    for is_followed in [false, true] {
        let fixture = fixture::host();
        let host = &fixture.host;
        let generation = fixture::terminal(host, 120, 40);
        let mut screen = ByteFollower::default();
        let started = std::time::Instant::now();
        screen.begin(
            started,
            generation,
            TtySize {
                cols: 120,
                rows: 40,
            },
        );
        screen.set_interest(started, interest);
        let clock = std::time::Instant::now();
        for round in 0..rounds {
            fixture::print(host, generation, chunk.as_bytes());
            if is_followed {
                // As often as the keeper reads, and a reading every 50 ms of output.
                let now = started + Duration::from_millis(round as u64 * 5);
                screen.follow(host, now).await;
                screen.poll(now);
            }
        }
        costs.push(clock.elapsed());
    }
    println!(
        "{MIB} MiB: keeping {:.2} s, keeping and following {:.2} s, following {:.2} s",
        costs[0].as_secs_f64(),
        costs[1].as_secs_f64(),
        costs[1].saturating_sub(costs[0]).as_secs_f64()
    );
}
