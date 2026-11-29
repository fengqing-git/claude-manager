//! cm-ssh against the system `ssh`, `scp`, `sftp` and `rsync`, through a latency-injecting
//! relay. Run it with `scripts/ssh-bench/run.sh` (starts the throwaway sshd first).
//!
//! ```sh
//! cargo run --release -p cm-ssh --example ssh_bench -- [--rtt 0,20,80] [--runs 2]
//!     [--only commands,file,tree,resync] [--out FILE]
//! ```
//!
//! Every copy is checked byte for byte (SHA-256) outside the timed part.

#![allow(clippy::unwrap_used, clippy::expect_used)]

#[path = "bench/data.rs"]
mod data;
#[path = "bench/relay.rs"]
mod relay;
#[path = "bench/report.rs"]
mod report;
#[path = "bench/scenarios.rs"]
mod scenarios;
#[path = "bench/tools.rs"]
mod tools;

use std::net::SocketAddr;
use std::path::PathBuf;
use std::sync::Arc;
use std::time::Duration;

use cm_ssh::{Credentials, Hop, HostKey, HostKeyCheck, Route, Transport};

pub const ROOT: &str = "/private/tmp/cm-ssh-bench";

pub struct Args {
    pub rtts: Vec<u64>,
    pub runs: usize,
    pub only: Vec<String>,
    pub out: Option<PathBuf>,
    pub scp_tree_full: bool,
}

fn args() -> Args {
    let mut args = Args {
        rtts: vec![0, 20, 80],
        runs: 2,
        only: Vec::new(),
        out: None,
        scp_tree_full: false,
    };
    let mut items = std::env::args().skip(1);
    while let Some(item) = items.next() {
        match item.as_str() {
            "--rtt" => {
                args.rtts = items
                    .next()
                    .unwrap()
                    .split(',')
                    .map(|rtt| rtt.parse().unwrap())
                    .collect();
            }
            "--runs" => args.runs = items.next().unwrap().parse().unwrap(),
            "--only" => {
                args.only = items
                    .next()
                    .unwrap()
                    .split(',')
                    .map(str::to_owned)
                    .collect()
            }
            "--out" => args.out = Some(PathBuf::from(items.next().unwrap())),
            "--scp-tree-full" => args.scp_tree_full = true,
            other => panic!("unknown argument {other}"),
        }
    }
    args
}

pub struct Bench {
    pub route: Route,
    pub target: tools::Target,
    pub rtt: u64,
    pub runs: usize,
    pub scp_tree_full: bool,
}

#[tokio::main(flavor = "multi_thread")]
async fn main() {
    let args = args();
    let etc = PathBuf::from(ROOT).join("etc");
    let port: u16 = std::fs::read_to_string(etc.join("port"))
        .expect("start scripts/ssh-bench/sshd.sh first")
        .trim()
        .parse()
        .unwrap();
    let key_path = etc.join("client_ed25519");
    let key =
        cm_ssh::decode_private_key(&std::fs::read_to_string(&key_path).unwrap(), None).unwrap();
    let host_key =
        HostKey::parse_openssh(&std::fs::read_to_string(etc.join("host_ed25519.pub")).unwrap())
            .unwrap();
    let sshd: SocketAddr = ([127, 0, 0, 1], port).into();
    let user = std::env::var("USER").unwrap();
    scenarios::prepare_data();
    let mut report = report::Report::new(&args);
    for &rtt in &args.rtts {
        let address = if rtt == 0 {
            sshd
        } else {
            relay::start(sshd, Duration::from_millis(rtt / 2))
                .await
                .unwrap()
        };
        let bench = Bench {
            route: Route {
                transport: Transport::Direct,
                hops: vec![Hop {
                    host: "127.0.0.1".into(),
                    port: address.port(),
                    user: user.clone(),
                    credentials: Credentials::Key(Arc::new(key.clone())),
                    host_key: HostKeyCheck::Expect(host_key.clone()),
                }],
            },
            target: tools::Target {
                address,
                key: key_path.display().to_string(),
            },
            rtt,
            runs: args.runs,
            scp_tree_full: args.scp_tree_full,
        };
        eprintln!("== RTT {rtt} ms");
        report.ciphers(&bench).await;
        let wanted = |name: &str| args.only.is_empty() || args.only.iter().any(|only| only == name);
        if wanted("commands") {
            report.extend(scenarios::commands(&bench).await);
        }
        if wanted("file") {
            report.extend(scenarios::big_file(&bench).await);
        }
        if wanted("tree") {
            report.extend(scenarios::tree(&bench).await);
        }
        if wanted("resync") {
            report.extend(scenarios::resync(&bench).await);
        }
    }
    let markdown = report.markdown();
    println!("{markdown}");
    if let Some(out) = args.out {
        std::fs::write(out, markdown).unwrap();
    }
}
