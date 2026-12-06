//! What the accounts' lists and the titles a phone sees cost the computer, with one account of
//! 5000 conversations and two of 300, in a minute of each: no phone; a phone showing the big
//! account's list with nothing running; the same while a conversation of each account runs, its
//! turns coming and its record growing; and the phone gone while they still run. Each says this
//! process's processor time (the daemon runs in it) on average and in its busiest second, its
//! memory, and what the lists read. A measurement, not a check; for the figures run it alone,
//! optimized (`LIST_COST_SECONDS` shortens the minute):
//! `cargo test --release -p cm-daemon --features fake --test remote_chats list_cost -- --ignored --nocapture`.

use std::path::{Path, PathBuf};
use std::time::Duration;

use cm_daemon::testing::{ListReads, list_reads};
use cm_platform::{ProcessIdentity, process_usage};
use serde_json::json;

use crate::accounts::{account, synced};
use crate::common::{canonical, project_dir, ready_instance, share};
use crate::resumed::{host_of, resume, turn};
use crate::setup::{Computer, PhoneLink};
use crate::support::commands_until;

const MIB: f64 = 1024.0 * 1024.0;
/// Project folders and conversations in each, by account.
const ACCOUNTS: [(&str, usize, usize); 3] = [("Work", 50, 100), ("Side", 10, 30), ("Lab", 10, 30)];
/// How often a running conversation's record grows, and how many growths a turn takes.
const WRITE_EVERY: Duration = Duration::from_millis(500);
const WRITES_A_TURN: u32 = 4;

fn phase_length() -> Duration {
    let seconds = std::env::var("LIST_COST_SECONDS")
        .ok()
        .and_then(|seconds| seconds.parse().ok())
        .unwrap_or(60);
    Duration::from_secs(seconds)
}

fn session(account: usize, folder: usize, number: usize) -> String {
    format!("{account:02x}{folder:06x}-0000-4000-8000-{number:012x}")
}

fn line(value: &serde_json::Value) -> String {
    format!("{value}\n")
}

/// Claude Code's record of a conversation: its first message and a reply.
fn record(library: &Path, cwd: &str, session: &str, minute: usize) -> PathBuf {
    let folder = library.join(cm_conversations::project_key(cwd));
    std::fs::create_dir_all(&folder).unwrap();
    let at = format!(
        "2026-11-{:02}T{:02}:{:02}:00.000Z",
        1 + minute / 1440 % 28,
        minute / 60 % 24,
        minute % 60
    );
    let path = folder.join(format!("{session}.jsonl"));
    let said = json!({"type": "user", "uuid": "00000000-0000-4000-8000-000000000001",
        "parentUuid": null, "cwd": cwd, "timestamp": at, "entrypoint": "cli", "sessionId": session,
        "message": {"role": "user", "content": format!("look into part {minute} of the build")}});
    let reply = json!({"type": "assistant", "uuid": "00000000-0000-4000-8000-000000000002",
        "parentUuid": "00000000-0000-4000-8000-000000000001", "cwd": cwd, "timestamp": at,
        "message": {"role": "assistant", "content": [{"type": "text", "text": "Looked. ".repeat(40)}]}});
    std::fs::write(&path, line(&said) + &line(&reply)).unwrap();
    path
}

/// What a phase cost.
struct Figures {
    name: &'static str,
    average: f64,
    busiest: f64,
    memory: f64,
    memory_most: f64,
    reads: ListReads,
}

fn usage(me: &ProcessIdentity) -> (Duration, u64) {
    let usage = process_usage(me).unwrap().unwrap();
    (usage.cpu_time, usage.memory)
}

fn since(after: ListReads, before: ListReads) -> ListReads {
    ListReads {
        builds: after.builds - before.builds,
        folder_reads: after.folder_reads - before.folder_reads,
        records: after.records - before.records,
        phone_lists: after.phone_lists - before.phone_lists,
        titles: after.titles - before.titles,
    }
}

/// This process's processor time each second for `length`, as a share of one core.
async fn sample(name: &'static str, length: Duration) -> Figures {
    let me = ProcessIdentity::of(std::process::id()).unwrap().unwrap();
    let reads = list_reads();
    let (first, _) = usage(&me);
    let started = tokio::time::Instant::now();
    let (mut last, mut busiest, mut memory_most) = (first, 0.0_f64, 0_u64);
    let mut ticks = tokio::time::interval(Duration::from_secs(1));
    ticks.tick().await;
    while started.elapsed() < length {
        ticks.tick().await;
        let (cpu, memory) = usage(&me);
        busiest = busiest.max((cpu - last).as_secs_f64());
        memory_most = memory_most.max(memory);
        last = cpu;
    }
    let (cpu, memory) = usage(&me);
    Figures {
        name,
        average: (cpu - first).as_secs_f64() / started.elapsed().as_secs_f64(),
        busiest,
        memory: memory as f64 / MIB,
        memory_most: memory_most.max(memory) as f64 / MIB,
        reads: since(list_reads(), reads),
    }
}

/// A conversation running on the daemon's runner, its record where Claude Code keeps it.
struct Running {
    host: String,
    session: String,
    record: PathBuf,
    cwd: String,
}

/// The running conversations' turns and growing records, for `length`.
async fn drive(computer: &Computer, running: &[Running], length: Duration) {
    let started = tokio::time::Instant::now();
    let mut ticks = tokio::time::interval(WRITE_EVERY);
    let mut written = 0_u32;
    while started.elapsed() < length {
        ticks.tick().await;
        written += 1;
        for conversation in running {
            let more = json!({"type": "assistant", "cwd": conversation.cwd,
                "sessionId": conversation.session, "timestamp": "2026-12-04T08:00:00.000Z",
                "message": {"role": "assistant", "content": [{"type": "text", "text": "Working. ".repeat(30)}]}});
            let mut file = std::fs::OpenOptions::new()
                .append(true)
                .open(&conversation.record)
                .unwrap();
            std::io::Write::write_all(&mut file, line(&more).as_bytes()).unwrap();
            if written.is_multiple_of(WRITES_A_TURN) {
                let id = format!("t{written}");
                turn(
                    computer,
                    &conversation.host,
                    &conversation.session,
                    &id,
                    "go on",
                    "Done.",
                );
            }
        }
    }
}

fn report(figures: &[Figures]) {
    eprintln!(
        "\n{:<34} {:>9} {:>9} {:>9} {:>9} {:>7} {:>8} {:>8} {:>7} {:>7}",
        "phase",
        "cpu avg",
        "cpu peak",
        "mem MiB",
        "mem peak",
        "builds",
        "rescans",
        "records",
        "lists",
        "titles"
    );
    for figure in figures {
        eprintln!(
            "{:<34} {:>8.1}% {:>8.1}% {:>9.0} {:>9.0} {:>7} {:>8} {:>8} {:>7} {:>7}",
            figure.name,
            figure.average * 100.0,
            figure.busiest * 100.0,
            figure.memory,
            figure.memory_most,
            figure.reads.builds,
            figure.reads.folder_reads,
            figure.reads.records,
            figure.reads.phone_lists,
            figure.reads.titles,
        );
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
#[ignore = "a measurement, not a check"]
async fn list_cost() {
    let length = phase_length();
    let mut computer = Computer::start().await;
    let run = &computer.served.run;
    let library = run.daemon.home().join(".claude").join("projects");
    let mut folders = Vec::new();
    let mut ids = Vec::new();
    let mut firsts = Vec::new();
    for (at, (name, projects, each)) in ACCOUNTS.iter().enumerate() {
        let id = match at {
            0 => account(&run.client, name).await,
            _ => ready_instance(&run.client, name).await.instance.id,
        };
        let shared = if at == 0 { None } else { Some(project_dir()) };
        let root = shared.as_ref().map_or(run.project.path(), |dir| dir.path());
        if at > 0 {
            share(&run.client, root, id).await;
        }
        synced(&run.client, id).await;
        let root = canonical(root);
        for project in 0..*projects {
            let cwd = root.join(format!("part-{project}"));
            std::fs::create_dir_all(&cwd).unwrap();
            let cwd = cwd.to_str().unwrap().to_owned();
            for number in 0..*each {
                let session = session(at, project, number);
                let path = record(&library, &cwd, &session, project * each + number);
                if project == 0 && number == 0 {
                    firsts.push((session, path, cwd.clone()));
                }
            }
        }
        folders.extend(shared);
        ids.push(id);
    }
    // The app's window reads each list once, as it does when it opens.
    for id in &ids {
        let index = run
            .client
            .call::<cm_proto::method::ConversationsIndex>(cm_proto::InstanceTarget {
                instance: id.to_string(),
            })
            .await
            .unwrap();
        eprintln!("{id}: {} conversations listed", index.conversations.len());
    }
    let mut figures = vec![sample("no phone, nothing running", length).await];

    let mut phone = computer.pair().await;
    phone.call("computer.watch", json!({})).await.unwrap();
    phone.call("chat.list", json!({})).await.unwrap();
    let big = ids[0].to_string();
    phone
        .call("list.watch", json!({"account": big}))
        .await
        .unwrap();
    phone
        .call("list.get", json!({"account": big}))
        .await
        .unwrap();
    let (phase, ()) = tokio::join!(
        sample("phone on the list, nothing running", length),
        phone.idle(length)
    );
    figures.push(phase);

    let mut running = Vec::new();
    for (at, (session, record, cwd)) in firsts.into_iter().enumerate() {
        let chat = json!({"instance": ids[at].to_string(), "session": session});
        phone
            .call(
                "chat.resume",
                resume(&chat, &format!("p-cost-{at}"), "go on"),
            )
            .await
            .unwrap();
        let host = host_of(&computer, &session).await.id;
        computer
            .served
            .hello(&host, u32::try_from(at + 1).unwrap(), &session)
            .await;
        commands_until(&computer.served.run.bridge(&host), |command| {
            command["type"] == "fill_prompt"
        })
        .await;
        running.push(Running {
            host,
            session,
            record,
            cwd,
        });
    }
    phone.call("chat.list", json!({})).await.unwrap();
    let (phase, (), ()) = tokio::join!(
        sample("phone on the list, 3 running", length),
        phone.idle(length),
        drive(&computer, &running, length),
    );
    figures.push(phase);

    gone(&mut phone).await;
    let (phase, ()) = tokio::join!(
        sample("phone gone, 3 running", length),
        drive(&computer, &running, length),
    );
    figures.push(phase);
    report(&figures);
    drop(folders);
    computer.served.stop().await;
}

/// The relay says the phone went.
async fn gone(phone: &mut PhoneLink) {
    let device = phone.phone.device;
    phone.relay.presence(device, false).await;
    phone.idle(Duration::from_secs(2)).await;
}
