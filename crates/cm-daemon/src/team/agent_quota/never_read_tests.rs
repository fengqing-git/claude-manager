//! Google's terms forbid other software to use Gemini CLI's sign-in: a member Gemini CLI has
//! nothing asked for it and its sign-in is never opened, beside a Kimi Code that is read.
#![cfg(unix)]

use std::io::Write;
use std::os::unix::fs::OpenOptionsExt;

use cm_store::{CrewMemberRecord, CrewProjectRecord, HostAgentRecord, Store, TeamWorkerRecord};
use tokio::io::{AsyncBufReadExt, BufReader};
use tokio::net::TcpListener;

use super::*;
use crate::events::EventBus;
use crate::store_handle::StoreHandle;
use crate::team::testing::FakeLinux;
use crate::team::{Computer, Linux};

const SIGN_IN: &str = r#"{"access_token":"tok-made-up","expiry_date":4102444800000}"#;

fn agent(id: &str, kind: &str, cli: Option<&str>) -> HostAgentRecord {
    HostAgentRecord {
        id: id.into(),
        name: id.into(),
        kind: kind.into(),
        cli: cli.map(str::to_owned),
        program: format!("/nowhere/{id}"),
        args: Vec::new(),
        model: None,
        effort: None,
        concurrency: 1,
        version: None,
        created_at: Timestamp::UNIX_EPOCH,
        codex_home: None,
    }
}

fn card(id: &str) -> CrewMemberRecord {
    CrewMemberRecord {
        id: format!("m{id}"),
        name: id.into(),
        avatar: "{}".into(),
        worker: TeamWorkerRecord::Agent(id.into()),
        worker_name: String::new(),
        is_lead: false,
        model: None,
        effort: None,
        tier: None,
        engine: None,
        seats: 1,
        note: None,
        is_held: false,
        template: None,
        held_by: None,
    }
}

fn store() -> StoreHandle {
    let mut store = Store::open_in_memory().unwrap();
    let agents = [
        agent("a0gem", "gemini", None),
        agent("a0kim", "cli", Some("kimi")),
        agent("a0own", "custom", None),
    ];
    for agent in &agents {
        store.add_host_agent(agent).unwrap();
    }
    store
        .save_crew_project(&CrewProjectRecord {
            id: "gaaaaa".into(),
            name: Some("App".into()),
            from_account: None,
            folders: "[]".into(),
            capacities: "[]".into(),
            ask_before_landing: false,
            settings: None,
            members: agents.iter().map(|agent| card(&agent.id)).collect(),
            created_at: Timestamp::UNIX_EPOCH,
            updated_at: Timestamp::UNIX_EPOCH,
        })
        .unwrap();
    StoreHandle::new(store)
}

/// The proxy the agents' environment names: it notes whom each connection asks for, then hangs
/// up, so that nothing leaves this computer.
async fn proxy() -> (String, Arc<Mutex<Vec<String>>>) {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let url = format!("http://{}", listener.local_addr().unwrap());
    let asked = Arc::new(Mutex::new(Vec::new()));
    let noted = Arc::clone(&asked);
    tokio::spawn(async move {
        while let Ok((stream, _)) = listener.accept().await {
            let mut line = String::new();
            BufReader::new(stream).read_line(&mut line).await.ok();
            noted.lock().unwrap().push(line.trim().to_owned());
        }
    });
    (url, asked)
}

#[tokio::test]
async fn a_member_gemini_cli_has_nothing_asked_and_its_sign_in_never_opened() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().canonicalize().unwrap();
    let home = root.join("home");
    let folder = home.join(".gemini");
    std::fs::create_dir_all(&folder).unwrap();
    // A pipe has a reader only once somebody opens it to read.
    let sign_in = folder.join("oauth_creds.json");
    nix::unistd::mkfifo(&sign_in, nix::sys::stat::Mode::S_IRWXU).unwrap();
    let kimi = home.join(".kimi-code/credentials");
    std::fs::create_dir_all(&kimi).unwrap();
    std::fs::write(
        kimi.join("kimi-code.json"),
        r#"{"access_token":"tok-made-up","expires_at":4102444800}"#,
    )
    .unwrap();
    let (proxy, asked) = proxy().await;
    let team = Team::new(
        store(),
        EventBus::new(),
        root.join("instances"),
        FakeLinux::new() as Arc<dyn Linux>,
        Computer::fixed(
            vec![
                ("PATH".to_owned(), "/usr/bin:/bin".to_owned()),
                ("HTTPS_PROXY".to_owned(), proxy),
            ],
            root.join("pids"),
            home,
            None,
        ),
        Box::new(|| cm_model::Language::En),
    );

    let permits = Arc::new(Semaphore::new(AT_ONCE));
    team.poll_agents(&permits).await;
    // Every read has its slot by now; one that opened the pipe is let go on, to see whom it asks.
    let mut was_opened = false;
    let started = Instant::now();
    while permits.available_permits() < AT_ONCE {
        assert!(
            started.elapsed() < VENDOR_LIMIT,
            "the reads are over in time"
        );
        let writer = std::fs::OpenOptions::new()
            .write(true)
            .custom_flags(libc::O_NONBLOCK)
            .open(&sign_in);
        if let Ok(mut pipe) = writer {
            was_opened = true;
            pipe.write_all(SIGN_IN.as_bytes()).ok();
        }
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
    assert!(!was_opened, "Gemini CLI's sign-in was opened");
    assert_eq!(
        *asked.lock().unwrap(),
        ["CONNECT api.kimi.com:443 HTTP/1.1"],
        "only Kimi Code's vendor is asked"
    );

    // As an agent without any source reads: no windows, and it takes work.
    let now = Timestamp::now();
    let gemini = team.agent_standing("a0gem", now);
    assert_eq!(gemini, team.agent_standing("a0own", now));
    assert!(gemini.windows.is_empty());
    assert_eq!(gemini.state(), cm_proto::TeamQuotaState::Available);
}
