//! A conversation goes on only once its account's are in place: while its Linux still moves them to
//! this computer the record may hold only its beginning, and before this computer's are mounted
//! there Linux's own disk may hold an old copy. What is missing then would never come back.

use std::time::Duration;

use cm_daemon::testing::{ProbeLaunch, Records, records_in_linux};
use cm_proto::{
    ChatHost, ChatHostEndedBy, ChatHostRoleState, ChatHostState, ChatHostTarget, StopInstance,
    method,
};
use serde_json::json;

use crate::record_gone_served::{args_of, taking_up, terminal_until};
use crate::served::{Served, eventually};
use crate::support::{NEXT, Run, SESSION, file_until};

/// More than a start takes that waits for nothing.
const A_WHILE: Duration = Duration::from_secs(1);

/// From now on the account of `host` finds its conversations as `records` says.
fn finds(run: &Run, host: &ChatHost, records: Records) {
    records_in_linux(run.daemon.paths.data_dir(), host.instance, records).unwrap();
}

/// The host of `session`, which is to go on while its account's are not in place, as `records`
/// says.
async fn waiting(served: &Served, session: &str, records: Records) -> ChatHost {
    let host = served.run.host().await;
    finds(&served.run, &host, records);
    let resume = taking_up(session);
    served.start_in(&host.id, resume).await.unwrap();
    let is_opening = |state: &ChatHostRoleState| *state == ChatHostRoleState::Starting;
    terminal_until(served, &host.id, is_opening).await;
    host
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn one_goes_on_only_once_all_of_it_is_there() {
    let served = Served::start().await;
    let host = waiting(&served, SESSION, Records::Moving).await;
    // A new one reads no record: it starts at once, the first of the two.
    let (_, started) = served.start_chat(json!({})).await;
    let args = args_of(&served, 1).await;
    assert!(args.contains(&started.chat.session), "{args:?}");
    tokio::time::sleep(A_WHILE).await;
    assert!(!served.run.ctl_file("claude-2.args").exists());

    finds(&served.run, &host, Records::Joined);
    let args = args_of(&served, 2).await;
    let is_resumed = args.windows(2).any(|pair| pair == ["--resume", SESSION]);
    assert!(is_resumed, "{args:?}");
    served.stop().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn one_goes_on_only_once_they_are_mounted() {
    let served = Served::start().await;
    let host = waiting(&served, SESSION, Records::Apart).await;
    for records in [Records::Apart, Records::Moving] {
        finds(&served.run, &host, records);
        tokio::time::sleep(A_WHILE).await;
        assert!(
            !served.run.ctl_file("claude-1.args").exists(),
            "{records:?}"
        );
    }
    finds(&served.run, &host, Records::Joined);
    let args = args_of(&served, 1).await;
    let is_resumed = args.windows(2).any(|pair| pair == ["--resume", SESSION]);
    assert!(is_resumed, "{args:?}");
    served.stop().await;
}

/// A move that ended without all of them keeps nobody waiting either.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn one_goes_on_at_once_where_nothing_is_being_moved() {
    let served = Served::start().await;
    let ended = [(Records::Joined, SESSION), (Records::Joining, NEXT)];
    for (run, (records, session)) in (1..).zip(ended) {
        let host = served.run.host().await;
        finds(&served.run, &host, records);
        let resume = taking_up(session);
        served.start_in(&host.id, resume).await.unwrap();
        tokio::time::timeout(Duration::from_secs(10), args_of(&served, run))
            .await
            .expect("it waits for nothing");
    }
    served.stop().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn one_closed_or_stopped_meanwhile_never_starts() {
    let served = Served::start().await;
    let closed = waiting(&served, SESSION, Records::Apart).await;
    let target = ChatHostTarget {
        host: closed.id.clone(),
    };
    let client = &served.run.client;
    client.call::<method::ChatHostEnd>(target).await.unwrap();
    finds(&served.run, &closed, Records::Joined);
    tokio::time::sleep(A_WHILE).await;

    let stopped = waiting(&served, NEXT, Records::Moving).await;
    let work = StopInstance {
        instance: "Work".into(),
        force: false,
    };
    client.call::<method::InstanceStop>(work).await.unwrap();
    let ended = ChatHostState::Ended {
        ended_by: ChatHostEndedBy::InstanceStopping,
    };
    eventually(|| async {
        let hosts = served.run.hosts().await;
        hosts
            .iter()
            .any(|host| host.id == stopped.id && host.state == ended)
    })
    .await;
    assert!(!served.run.ctl_file("claude-1.args").exists());
    served.stop().await;
}

/// The bound of a lead's start is its Claude Code's, not that of what it waits for.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_lead_is_not_stuck_while_it_waits() {
    let run = Run::start().await;
    let host = run.host().await;
    finds(&run, &host, Records::Moving);
    let bound = Duration::from_secs(1);
    let launch = ProbeLaunch::Resume(SESSION.into());
    let probe = run
        .chat_with(&host.id, launch, |setup| setup.lead = Some(bound))
        .await;
    tokio::time::sleep(3 * bound).await;
    assert!(!probe.status().is_stuck);
    assert!(!run.ctl_file("claude-1.args").exists());

    finds(&run, &host, Records::Joined);
    file_until(&run.ctl_file("claude-1.args"), |bytes| !bytes.is_empty()).await;
    eventually(|| async { probe.status().is_stuck }).await;
    run.stop().await;
}
