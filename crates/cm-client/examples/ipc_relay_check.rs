//! Local checks of `ipc_relay` on macOS or Linux, against a stand-in daemon on a Unix socket
//! under a temporary `CM_HOME`: no daemon, a daemon that does not answer or speaks another
//! protocol, listening on 127.0.0.1 only, a port in use, closing from either side, four
//! connections carrying 50 MiB each way at once (both ends' SHA-256 compared with `shasum`),
//! `ipc_probe` through a Unix socket standing in for `ssh -L`, the log lines, and the end of
//! standard input. Not part of any release.
//!
//! ```text
//! cargo build -p cm-client --example ipc_relay --example ipc_probe --example ipc_relay_check
//! target/debug/examples/ipc_relay_check target/debug/examples/ipc_relay target/debug/examples/ipc_probe
//! ```

#[cfg(unix)]
#[tokio::main(flavor = "multi_thread", worker_threads = 4)]
async fn main() -> std::process::ExitCode {
    check::run().await
}

#[cfg(not(unix))]
fn main() {
    eprintln!("ipc_relay_check runs on macOS or Linux");
}

#[cfg(unix)]
mod check {
    use std::collections::HashMap;
    use std::io::{BufRead, BufReader, Read, Write};
    use std::net::{Ipv4Addr, TcpListener as StdTcpListener};
    use std::os::unix::fs::PermissionsExt;
    use std::path::{Path, PathBuf};
    use std::process::{Child, ChildStdin, Command, ExitCode, Stdio};
    use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
    use std::time::{Duration, Instant};

    use bytes::BytesMut;
    use cm_model::{Language, Profile};
    use cm_platform::ipc;
    use cm_proto::method::{InstanceList, Method};
    use cm_proto::{
        ApiError, ClientHello, ClientKind, Frame, FrameCodec, Mismatch, PROTOCOL_VERSION, Request,
        Response, ServerHello, VERSION, Welcome,
    };
    use futures::{SinkExt, StreamExt};
    use serde::Serialize;
    use tokio::io::{AsyncRead, AsyncReadExt, AsyncWrite, AsyncWriteExt};
    use tokio::net::{TcpStream, UnixListener};
    use tokio::sync::{Notify, mpsc};
    use tokio::task::JoinSet;
    use tokio_util::codec::{Framed, FramedParts};

    const BIG: u64 = 50 * 1024 * 1024;
    const CHUNK: usize = 64 * 1024;
    const EXCHANGES: [(&str, &str); 4] = [
        ("x1", "exchange-daemon-closes"),
        ("x2", "exchange-daemon-closes"),
        ("x3", "exchange-client-closes"),
        ("x4", "exchange-client-closes"),
    ];

    type Outcome = Result<String, String>;

    fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
        mutex.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn expect(condition: bool, otherwise: impl Into<String>) -> Result<(), String> {
        if condition {
            Ok(())
        } else {
            Err(otherwise.into())
        }
    }

    fn text(error: impl std::fmt::Display) -> String {
        error.to_string()
    }

    pub async fn run() -> ExitCode {
        let mut args = std::env::args_os().skip(1).map(PathBuf::from);
        let (Some(relay), Some(probe), None) = (args.next(), args.next(), args.next()) else {
            eprintln!("usage: ipc_relay_check <ipc_relay program> <ipc_probe program>");
            return ExitCode::from(2);
        };
        let folder = match tempfile::tempdir() {
            Ok(folder) => folder,
            Err(error) => {
                eprintln!("no temporary folder: {error}");
                return ExitCode::FAILURE;
            }
        };
        let checks = Checks {
            relay,
            probe,
            root: folder.path().to_owned(),
        };
        let mut report = Report::default();
        report.check("no daemon (no socket)", checks.no_daemon_absent().await);
        report.check("no daemon (stale socket)", checks.no_daemon_stale().await);
        let daemon = match checks.start_daemon() {
            Ok(daemon) => daemon,
            Err(error) => {
                report.check("stand-in daemon", Err(error));
                return report.finish(None);
            }
        };
        report.check("daemon silent", checks.daemon_silent(&daemon).await);
        report.check("other protocol", checks.other_protocol(&daemon).await);
        let (mut relay, port) = match checks.start_relay(&daemon).await {
            Ok(started) => started,
            Err(error) => {
                report.check("start", Err(error));
                return report.finish(None);
            }
        };
        report.check(
            "start",
            Ok(format!("DAEMON {VERSION}, LISTENING 127.0.0.1:{port}")),
        );
        let mut peers = HashMap::new();
        report.check("only 127.0.0.1", checks.only_loopback(&relay, port).await);
        report.check(
            "port busy",
            checks.port_busy(&daemon, port, &mut peers).await,
        );
        report.check(
            "close from client",
            close_from_client(&daemon, port, &mut peers).await,
        );
        report.check(
            "close from daemon",
            close_from_daemon(port, &mut peers).await,
        );
        report.check(
            "4 connections x 50 MiB each way",
            checks.exchange(&daemon, port, &mut peers).await,
        );
        report.check("probe", checks.probe(&daemon, port).await);
        report.check("log lines", log_lines(&relay, &peers).await);
        report.check("input ended", input_ended(&mut relay, &daemon, port).await);
        report.finish(Some(&relay))
    }

    #[derive(Default)]
    struct Report {
        failed: usize,
    }

    impl Report {
        fn check(&mut self, name: &str, outcome: Outcome) {
            match outcome {
                Ok(detail) => println!("PASS {name}: {detail}"),
                Err(detail) => {
                    self.failed += 1;
                    println!("FAIL {name}: {detail}");
                }
            }
        }

        fn finish(self, relay: Option<&Relay>) -> ExitCode {
            if self.failed == 0 {
                println!("ALL PASSED");
                return ExitCode::SUCCESS;
            }
            if let Some(relay) = relay {
                let log = relay.log();
                println!("--- the relay's last lines on standard error:");
                for line in log.iter().skip(log.len().saturating_sub(40)) {
                    println!("{line}");
                }
            }
            println!("{} FAILED", self.failed);
            ExitCode::FAILURE
        }
    }

    /// One `ipc_relay` run, with its standard input held open until `end_input`.
    struct Relay {
        child: Child,
        input: Option<ChildStdin>,
        lines: mpsc::UnboundedReceiver<String>,
        log: Arc<Mutex<Vec<String>>>,
    }

    impl Relay {
        fn start(program: &Path, home: &Path, listen: &str) -> Result<Self, String> {
            let mut child = Command::new(program)
                .arg("--listen")
                .arg(listen)
                .env("CM_HOME", home)
                .env("CM_PROFILE", "dev")
                .stdin(Stdio::piped())
                .stdout(Stdio::piped())
                .stderr(Stdio::piped())
                .spawn()
                .map_err(|error| format!("cannot start the relay: {error}"))?;
            let input = child.stdin.take();
            let stdout = child.stdout.take().ok_or("no standard output")?;
            let stderr = child.stderr.take().ok_or("no standard error")?;
            let (sender, lines) = mpsc::unbounded_channel();
            std::thread::spawn(move || {
                for line in BufReader::new(stdout).lines() {
                    let Ok(line) = line else { break };
                    if sender.send(line).is_err() {
                        break;
                    }
                }
            });
            let log = Arc::new(Mutex::new(Vec::new()));
            let sink = Arc::clone(&log);
            std::thread::spawn(move || {
                for line in BufReader::new(stderr).lines() {
                    let Ok(line) = line else { break };
                    lock(&sink).push(line);
                }
            });
            Ok(Self {
                child,
                input,
                lines,
                log,
            })
        }

        /// The next line on standard output; `None` once it ended or after `wait`.
        async fn next_line(&mut self, wait: Duration) -> Option<String> {
            tokio::time::timeout(wait, self.lines.recv())
                .await
                .ok()
                .flatten()
        }

        /// Its exit code, or `None` while it still runs after `wait`.
        async fn exit_code(&mut self, wait: Duration) -> Option<i32> {
            let deadline = Instant::now() + wait;
            loop {
                match self.child.try_wait() {
                    Ok(Some(status)) => return Some(status.code().unwrap_or(-1)),
                    Ok(None) if Instant::now() < deadline => {
                        tokio::time::sleep(Duration::from_millis(50)).await;
                    }
                    _ => return None,
                }
            }
        }

        /// What it printed on standard output up to its end.
        async fn rest_of_output(&mut self) -> Vec<String> {
            let mut lines = Vec::new();
            while let Some(line) = self.next_line(Duration::from_secs(2)).await {
                lines.push(line);
            }
            lines
        }

        /// As an SSH session going away does.
        fn end_input(&mut self) {
            self.input = None;
        }

        fn log(&self) -> Vec<String> {
            lock(&self.log).clone()
        }

        fn pid(&self) -> u32 {
            self.child.id()
        }
    }

    impl Drop for Relay {
        fn drop(&mut self) {
            let _ = self.child.kill();
            let _ = self.child.wait();
        }
    }

    /// What a relay that ends by itself printed, and how it ended.
    struct Ended {
        output: Vec<String>,
        code: Option<i32>,
    }

    #[derive(Debug, Clone, Copy, PartialEq, Eq)]
    enum Greeting {
        Welcome,
        Mismatch,
        Silent,
    }

    /// What the stand-in daemon saw, in order.
    #[derive(Debug, Clone, PartialEq, Eq)]
    enum Seen {
        /// A connection that began with a handshake ended; the methods it asked for.
        Handshake {
            client: ClientKind,
            requests: Vec<String>,
        },
        Opened(String),
        /// The client side of a test connection ended after this many bytes.
        ClientGone(String, u64),
        /// The stand-in closed a test connection.
        Closed(String),
    }

    struct Daemon {
        greeting: Mutex<Greeting>,
        seen: Mutex<Vec<Seen>>,
        changed: Notify,
        data: PathBuf,
    }

    impl Daemon {
        fn record(&self, seen: Seen) {
            lock(&self.seen).push(seen);
            self.changed.notify_waiters();
        }

        fn seen(&self) -> Vec<Seen> {
            lock(&self.seen).clone()
        }

        fn greet_with(&self, greeting: Greeting) {
            *lock(&self.greeting) = greeting;
        }

        /// Whether `test` holds for what was seen, waiting up to `wait` for it.
        async fn wait_for(&self, wait: Duration, test: impl Fn(&[Seen]) -> bool) -> bool {
            let deadline = tokio::time::Instant::now() + wait;
            loop {
                let changed = self.changed.notified();
                if test(&lock(&self.seen)) {
                    return true;
                }
                if tokio::time::timeout_at(deadline, changed).await.is_err() {
                    return test(&lock(&self.seen));
                }
            }
        }

        /// The handshakes seen after the first `since` events.
        fn handshakes_since(&self, since: usize) -> Vec<(ClientKind, Vec<String>)> {
            lock(&self.seen)
                .iter()
                .skip(since)
                .filter_map(|seen| match seen {
                    Seen::Handshake { client, requests } => Some((*client, requests.clone())),
                    _ => None,
                })
                .collect()
        }
    }

    struct Checks {
        relay: PathBuf,
        probe: PathBuf,
        root: PathBuf,
    }

    impl Checks {
        fn home(&self) -> PathBuf {
            self.root.join("home")
        }

        async fn run_to_end(
            &self,
            home: &Path,
            listen: &str,
            wait: Duration,
        ) -> Result<Ended, String> {
            let mut relay = Relay::start(&self.relay, home, listen)?;
            let code = relay.exit_code(wait).await;
            let output = relay.rest_of_output().await;
            Ok(Ended { output, code })
        }

        async fn no_daemon_absent(&self) -> Outcome {
            let home = self.root.join("empty-home");
            std::fs::create_dir_all(&home).map_err(text)?;
            let port = free_port()?;
            let ended = self
                .run_to_end(&home, &format!("127.0.0.1:{port}"), Duration::from_secs(10))
                .await?;
            expect(
                ended.output == ["NO_DAEMON"],
                format!("standard output {:?}", ended.output),
            )?;
            expect(ended.code == Some(4), format!("exit code {:?}", ended.code))?;
            expect(!port_open(port).await, "its port is open")?;
            let made = std::fs::read_dir(&home).map_err(text)?.count();
            expect(made == 0, format!("{made} entries appeared under CM_HOME"))?;
            Ok("NO_DAEMON, exit code 4, port closed, nothing created".into())
        }

        async fn no_daemon_stale(&self) -> Outcome {
            let home = self.root.join("stale-home");
            let run = home.join("run");
            std::fs::create_dir_all(&run).map_err(text)?;
            drop(std::os::unix::net::UnixListener::bind(run.join("cm.sock")).map_err(text)?);
            let port = free_port()?;
            let ended = self
                .run_to_end(&home, &format!("127.0.0.1:{port}"), Duration::from_secs(10))
                .await?;
            expect(
                ended.output == ["NO_DAEMON"],
                format!("standard output {:?}", ended.output),
            )?;
            expect(ended.code == Some(4), format!("exit code {:?}", ended.code))?;
            Ok("NO_DAEMON, exit code 4".into())
        }

        fn start_daemon(&self) -> Result<Arc<Daemon>, String> {
            let run = self.home().join("run");
            std::fs::create_dir_all(&run).map_err(text)?;
            std::fs::set_permissions(&run, std::fs::Permissions::from_mode(0o700)).map_err(text)?;
            let data = self.root.join("data");
            std::fs::create_dir_all(&data).map_err(text)?;
            let listener = ipc::Listener::bind(&run.join("cm.sock")).map_err(text)?;
            let daemon = Arc::new(Daemon {
                greeting: Mutex::new(Greeting::Welcome),
                seen: Mutex::default(),
                changed: Notify::new(),
                data,
            });
            tokio::spawn(serve_daemon(listener, Arc::clone(&daemon)));
            Ok(daemon)
        }

        async fn daemon_silent(&self, daemon: &Arc<Daemon>) -> Outcome {
            daemon.greet_with(Greeting::Silent);
            let since = daemon.seen().len();
            let started = Instant::now();
            let port = free_port()?;
            let ended = self
                .run_to_end(
                    &self.home(),
                    &format!("127.0.0.1:{port}"),
                    Duration::from_secs(15),
                )
                .await?;
            let took = started.elapsed().as_secs_f64();
            expect(
                ended.output == ["NO_DAEMON"],
                format!("standard output {:?}", ended.output),
            )?;
            expect(ended.code == Some(4), format!("exit code {:?}", ended.code))?;
            let seen = daemon
                .wait_for(Duration::from_secs(3), |seen| {
                    seen.iter()
                        .skip(since)
                        .any(|seen| matches!(seen, Seen::Handshake { .. }))
                })
                .await;
            expect(seen, "the stand-in saw no handshake")?;
            let handshakes = daemon.handshakes_since(since);
            expect(
                handshakes.iter().all(|(_, requests)| requests.is_empty()),
                format!("requests {handshakes:?}"),
            )?;
            Ok(format!("NO_DAEMON after {took:.1} s, exit code 4"))
        }

        async fn other_protocol(&self, daemon: &Arc<Daemon>) -> Outcome {
            daemon.greet_with(Greeting::Mismatch);
            let since = daemon.seen().len();
            let port = free_port()?;
            let ended = self
                .run_to_end(
                    &self.home(),
                    &format!("127.0.0.1:{port}"),
                    Duration::from_secs(10),
                )
                .await?;
            expect(
                ended.output == ["DAEMON 9.9.9"],
                format!("standard output {:?}", ended.output),
            )?;
            expect(ended.code == Some(6), format!("exit code {:?}", ended.code))?;
            let seen = daemon
                .wait_for(Duration::from_secs(3), |seen| {
                    seen.iter()
                        .skip(since)
                        .any(|seen| matches!(seen, Seen::Handshake { .. }))
                })
                .await;
            expect(seen, "the stand-in saw no handshake")?;
            let handshakes = daemon.handshakes_since(since);
            expect(
                handshakes.iter().all(|(_, requests)| requests.is_empty()),
                format!("it asked for {handshakes:?}"),
            )?;
            Ok("named the daemon, asked for nothing, exit code 6 without listening".into())
        }

        async fn start_relay(&self, daemon: &Arc<Daemon>) -> Result<(Relay, u16), String> {
            daemon.greet_with(Greeting::Welcome);
            let since = daemon.seen().len();
            let port = free_port()?;
            let mut relay = Relay::start(&self.relay, &self.home(), &format!("127.0.0.1:{port}"))?;
            let first = relay.next_line(Duration::from_secs(10)).await;
            expect(
                first.as_deref() == Some(format!("DAEMON {VERSION}").as_str()),
                format!("first line {first:?}"),
            )?;
            let second = relay.next_line(Duration::from_secs(5)).await;
            expect(
                second.as_deref() == Some(format!("LISTENING 127.0.0.1:{port}").as_str()),
                format!("second line {second:?}"),
            )?;
            daemon
                .wait_for(Duration::from_secs(3), |seen| {
                    seen.iter()
                        .skip(since)
                        .any(|seen| matches!(seen, Seen::Handshake { .. }))
                })
                .await;
            let handshakes = daemon.handshakes_since(since);
            expect(
                handshakes == [(ClientKind::Cli, Vec::new())],
                format!("handshakes {handshakes:?}"),
            )?;
            Ok((relay, port))
        }

        async fn only_loopback(&self, relay: &Relay, port: u16) -> Outcome {
            let output = Command::new("lsof")
                .args(["-nP", "-a", "-p", &relay.pid().to_string()])
                .args(["-iTCP", "-sTCP:LISTEN", "-Fn"])
                .output()
                .map_err(|error| format!("lsof: {error}"))?;
            let listening: Vec<String> = String::from_utf8_lossy(&output.stdout)
                .lines()
                .filter_map(|line| line.strip_prefix('n'))
                .map(str::to_owned)
                .collect();
            expect(
                listening == [format!("127.0.0.1:{port}")],
                format!("listening on {listening:?}"),
            )?;
            // A proxy's TUN device (198.18.0.0/15) takes any connection itself: left out.
            let (tunnels, others): (Vec<Ipv4Addr>, Vec<Ipv4Addr>) = other_addresses()
                .into_iter()
                .partition(|address| matches!(address.octets(), [198, 18 | 19, ..]));
            let opens = parse_log(&relay.log()).0.len();
            let mut refused = 0;
            for address in &others {
                let attempt = tokio::time::timeout(
                    Duration::from_secs(1),
                    TcpStream::connect((*address, port)),
                )
                .await;
                if !matches!(attempt, Ok(Ok(_))) {
                    refused += 1;
                }
            }
            tokio::time::sleep(Duration::from_millis(300)).await;
            let reached = parse_log(&relay.log()).0.len() - opens;
            expect(
                reached == 0,
                format!("{reached} connection(s) to other addresses reached the relay"),
            )?;
            for listen in [
                format!("0.0.0.0:{port}"),
                format!("localhost:{port}"),
                format!("[::1]:{port}"),
                format!("192.0.2.1:{port}"),
            ] {
                let ended = self
                    .run_to_end(&self.home(), &listen, Duration::from_secs(5))
                    .await?;
                expect(
                    ended.code == Some(2) && ended.output.is_empty(),
                    format!(
                        "--listen {listen}: exit {:?}, output {:?}",
                        ended.code, ended.output
                    ),
                )?;
            }
            Ok(format!(
                "lsof shows only 127.0.0.1:{port}; none of {} other address(es) of this machine \
                 reached the relay ({refused} refused outright, {} TUN address(es) left out); \
                 0.0.0.0, localhost, ::1 and 192.0.2.1 refused with exit code 2",
                others.len(),
                tunnels.len()
            ))
        }

        async fn port_busy(
            &self,
            daemon: &Arc<Daemon>,
            port: u16,
            peers: &mut HashMap<String, u16>,
        ) -> Outcome {
            let ended = self
                .run_to_end(
                    &self.home(),
                    &format!("127.0.0.1:{port}"),
                    Duration::from_secs(10),
                )
                .await?;
            expect(
                ended.output == [format!("DAEMON {VERSION}"), "PORT_BUSY".to_owned()],
                format!("standard output {:?}", ended.output),
            )?;
            expect(ended.code == Some(3), format!("exit code {:?}", ended.code))?;
            let stream = open_test(port, "p1", "hold", 0).await?;
            peers.insert("p1".to_owned(), local_port(&stream)?);
            let opened = daemon
                .wait_for(Duration::from_secs(5), |seen| seen.contains(&opened("p1")))
                .await;
            drop(stream);
            expect(opened, "the first relay took no connection afterwards")?;
            let gone = daemon
                .wait_for(Duration::from_secs(5), |seen| seen.contains(&gone("p1", 0)))
                .await;
            expect(gone, "that connection did not close")?;
            Ok("PORT_BUSY with exit code 3; the first relay still relays".into())
        }

        async fn exchange(
            &self,
            daemon: &Arc<Daemon>,
            port: u16,
            peers: &mut HashMap<String, u16>,
        ) -> Outcome {
            let started = Instant::now();
            let mut exchanges = JoinSet::new();
            for (label, mode) in EXCHANGES {
                let (daemon, data) = (Arc::clone(daemon), daemon.data.clone());
                exchanges.spawn(async move {
                    let exchanged = tokio::time::timeout(
                        Duration::from_secs(180),
                        exchange_one(port, label, mode, &data, &daemon),
                    )
                    .await
                    .unwrap_or_else(|_| Err("ran out of time".into()));
                    (label, exchanged)
                });
            }
            let mut failures = Vec::new();
            while let Some(joined) = exchanges.join_next().await {
                match joined {
                    Ok((label, Ok(local))) => {
                        peers.insert(label.to_owned(), local);
                    }
                    Ok((label, Err(error))) => failures.push(format!("{label}: {error}")),
                    Err(error) => failures.push(error.to_string()),
                }
            }
            let secs = started.elapsed().as_secs_f64();
            expect(failures.is_empty(), failures.join("; "))?;
            let seen = daemon.seen();
            let position = |wanted: &dyn Fn(&Seen) -> bool| seen.iter().position(wanted);
            let mut last_open = 0;
            let mut first_end = usize::MAX;
            for (label, _) in EXCHANGES {
                let open = position(&|seen| *seen == opened(label)).ok_or("an open is missing")?;
                let end = position(
                    &|seen| matches!(seen, Seen::Closed(l) | Seen::ClientGone(l, _) if l == label),
                )
                .ok_or("an end is missing")?;
                last_open = last_open.max(open);
                first_end = first_end.min(end);
            }
            expect(
                last_open < first_end,
                "the four connections did not overlap",
            )?;
            let hashes = self.compare_hashes()?;
            Ok(format!(
                "all 4 open at once; {} SHA-256 pairs equal, every file {BIG} bytes; {:.0} MiB in \
                 {secs:.1} s ({:.0} MiB/s through the relay)",
                hashes,
                (8 * BIG) as f64 / 1_048_576.0,
                (8 * BIG) as f64 / 1_048_576.0 / secs
            ))
        }

        /// Both ends of each direction of each exchange: same size and SHA-256.
        fn compare_hashes(&self) -> Result<usize, String> {
            let data = self.root.join("data");
            let mut pairs = Vec::new();
            for (label, _) in EXCHANGES {
                for direction in ["up", "down"] {
                    pairs.push((
                        data.join(format!("{label}.{direction}.sent")),
                        data.join(format!("{label}.{direction}.recv")),
                    ));
                }
            }
            let files: Vec<&PathBuf> = pairs.iter().flat_map(|(a, b)| [a, b]).collect();
            for file in &files {
                let size = std::fs::metadata(file).map_err(text)?.len();
                expect(size == BIG, format!("{} has {size} bytes", file.display()))?;
            }
            let output = Command::new("shasum")
                .args(["-a", "256"])
                .args(files)
                .output()
                .map_err(|error| format!("shasum: {error}"))?;
            expect(output.status.success(), "shasum failed")?;
            let sums: HashMap<PathBuf, String> = String::from_utf8_lossy(&output.stdout)
                .lines()
                .filter_map(|line| {
                    let (sum, file) = line.split_once("  ")?;
                    Some((PathBuf::from(file), sum.to_owned()))
                })
                .collect();
            for (sent, received) in &pairs {
                let (a, b) = (sums.get(sent), sums.get(received));
                expect(
                    a.is_some() && a == b,
                    format!("{} {a:?} but {} {b:?}", sent.display(), received.display()),
                )?;
            }
            Ok(pairs.len())
        }

        async fn probe(&self, daemon: &Arc<Daemon>, port: u16) -> Outcome {
            let bridge = self.root.join("bridge.sock");
            let listener = UnixListener::bind(&bridge).map_err(text)?;
            tokio::spawn(forward_to(listener, port));
            let since = daemon.seen().len();
            let once = self.run_probe(&bridge, None).await?;
            for wanted in ["ACCOUNTS 2", "fake-one\trunning", "fake-two\tstopped"] {
                expect(once.contains(wanted), format!("no {wanted:?} in {once:?}"))?;
            }
            let many = self.run_probe(&bridge, Some(6)).await?;
            expect(
                many.contains("PARALLEL 6 ok=6"),
                format!("parallel run printed {many:?}"),
            )?;
            let listed = daemon
                .wait_for(Duration::from_secs(5), |seen| {
                    seen.iter()
                        .skip(since)
                        .filter(|seen| matches!(seen, Seen::Handshake { .. }))
                        .count()
                        >= 8
                })
                .await;
            let handshakes = daemon.handshakes_since(since);
            expect(listed, format!("only {} handshakes", handshakes.len()))?;
            expect(
                handshakes.iter().all(|(client, requests)| {
                    *client == ClientKind::Cli && requests == &[InstanceList::NAME.to_owned()]
                }),
                format!("handshakes {handshakes:?}"),
            )?;
            Ok(format!(
                "listed 2 accounts, then 6 connections at once; {} connections asked for \
                 instance.list only",
                handshakes.len()
            ))
        }

        async fn run_probe(
            &self,
            socket: &Path,
            parallel: Option<usize>,
        ) -> Result<String, String> {
            let mut command = Command::new(&self.probe);
            command.arg("--socket").arg(socket);
            if let Some(count) = parallel {
                command.arg("--parallel").arg(count.to_string());
            }
            let output = tokio::task::spawn_blocking(move || command.output())
                .await
                .map_err(text)?
                .map_err(|error| format!("ipc_probe: {error}"))?;
            let printed = String::from_utf8_lossy(&output.stdout).into_owned();
            expect(
                output.status.success(),
                format!(
                    "ipc_probe failed ({}): {printed}{}",
                    output.status,
                    String::from_utf8_lossy(&output.stderr)
                ),
            )?;
            Ok(printed)
        }
    }

    async fn close_from_client(
        daemon: &Arc<Daemon>,
        port: u16,
        peers: &mut HashMap<String, u16>,
    ) -> Outcome {
        let stream = open_test(port, "i1", "hold", 0).await?;
        peers.insert("i1".to_owned(), local_port(&stream)?);
        let opened = daemon
            .wait_for(Duration::from_secs(5), |seen| seen.contains(&opened("i1")))
            .await;
        expect(opened, "the stand-in never saw the connection")?;
        let started = Instant::now();
        drop(stream);
        let gone = daemon
            .wait_for(Duration::from_secs(2), |seen| seen.contains(&gone("i1", 0)))
            .await;
        expect(gone, "the stand-in did not see the client close within 2 s")?;
        Ok(format!(
            "the stand-in saw the end {:.0} ms after the client closed",
            started.elapsed().as_secs_f64() * 1000.0
        ))
    }

    async fn close_from_daemon(port: u16, peers: &mut HashMap<String, u16>) -> Outcome {
        let mut stream = open_test(port, "i2", "close-now", 0).await?;
        peers.insert("i2".to_owned(), local_port(&stream)?);
        let started = Instant::now();
        let ended = tokio::time::timeout(Duration::from_secs(2), count_to_end(&mut stream)).await;
        expect(
            matches!(ended, Ok(0)),
            format!("the client did not see the end within 2 s ({ended:?})"),
        )?;
        Ok(format!(
            "the client saw the end {:.0} ms after connecting (the stand-in closes after 200 ms)",
            started.elapsed().as_secs_f64() * 1000.0
        ))
    }

    async fn log_lines(relay: &Relay, peers: &HashMap<String, u16>) -> Outcome {
        let deadline = Instant::now() + Duration::from_secs(8);
        let (opens, closes) = loop {
            let (opens, closes) = parse_log(&relay.log());
            if opens.len() == closes.len() || Instant::now() >= deadline {
                break (opens, closes);
            }
            tokio::time::sleep(Duration::from_millis(100)).await;
        };
        expect(
            opens.len() == closes.len(),
            format!(
                "{} OPEN lines but {} CLOSE lines",
                opens.len(),
                closes.len()
            ),
        )?;
        let by_port: HashMap<u16, &Close> = opens
            .iter()
            .filter_map(|(id, peer)| Some((*peer, closes.get(id)?)))
            .collect();
        let mut wanted: Vec<(&str, u64, u64, &str)> = vec![
            ("p1", 0, 0, "client_closed"),
            ("i1", 0, 0, "client_closed"),
            ("i2", 0, 0, "daemon_closed"),
        ];
        for (label, mode) in EXCHANGES {
            let end = if mode == "exchange-daemon-closes" {
                "daemon_closed"
            } else {
                "client_closed"
            };
            wanted.push((label, BIG, BIG, end));
        }
        for (label, up, down, end) in wanted {
            let header = header(label, mode_of(label), up).len() as u64;
            let peer = peers
                .get(label)
                .ok_or_else(|| format!("no peer for {label}"))?;
            let close = by_port
                .get(peer)
                .ok_or_else(|| format!("no CLOSE line for {label}"))?;
            expect(
                close.to_daemon == header + up && close.to_client == down && close.end == end,
                format!(
                    "{label}: {close:?}, expected to_daemon={} to_client={down} end={end}",
                    header + up
                ),
            )?;
        }
        Ok(format!(
            "{} connections, each with OPEN and CLOSE; byte counts and ends as expected",
            opens.len()
        ))
    }

    async fn input_ended(relay: &mut Relay, daemon: &Arc<Daemon>, port: u16) -> Outcome {
        let mut streams = Vec::new();
        let mut ports = Vec::new();
        for label in ["h1", "h2", "h3"] {
            let stream = open_test(port, label, "hold", 0).await?;
            ports.push(local_port(&stream)?);
            streams.push(stream);
        }
        let opened = daemon
            .wait_for(Duration::from_secs(5), |seen| {
                ["h1", "h2", "h3"]
                    .iter()
                    .all(|label| seen.contains(&opened(label)))
            })
            .await;
        expect(opened, "the stand-in did not see all three connections")?;
        let started = Instant::now();
        relay.end_input();
        let mut ends = JoinSet::new();
        for mut stream in streams {
            ends.spawn(async move {
                tokio::time::timeout(Duration::from_secs(5), count_to_end(&mut stream)).await
            });
        }
        while let Some(joined) = ends.join_next().await {
            expect(
                matches!(joined, Ok(Ok(0))),
                format!("a client did not see the end: {joined:?}"),
            )?;
        }
        let gone = daemon
            .wait_for(Duration::from_secs(5), |seen| {
                ["h1", "h2", "h3"]
                    .iter()
                    .all(|label| seen.contains(&gone(label, 0)))
            })
            .await;
        expect(gone, "the stand-in did not see all three end")?;
        let code = relay.exit_code(Duration::from_secs(8)).await;
        expect(code == Some(0), format!("exit code {code:?}"))?;
        let secs = started.elapsed().as_secs_f64();
        tokio::time::sleep(Duration::from_millis(200)).await;
        let (opens, closes) = parse_log(&relay.log());
        for peer in &ports {
            let close = opens
                .iter()
                .find(|(_, open)| open == peer)
                .and_then(|(id, _)| closes.get(id))
                .ok_or_else(|| format!("no CLOSE line for the connection from port {peer}"))?;
            expect(close.end == "relay_exit", format!("{close:?}"))?;
        }
        expect(!port_open(port).await, "the port still takes connections")?;
        Ok(format!(
            "3 connections closed on both sides and the relay exited with code 0 in {secs:.2} s; \
             the port is closed"
        ))
    }

    #[derive(Debug)]
    struct Close {
        to_daemon: u64,
        to_client: u64,
        end: String,
    }

    /// `OPEN` lines as (id, peer port) and `CLOSE` lines by id.
    fn parse_log(log: &[String]) -> (Vec<(String, u16)>, HashMap<String, Close>) {
        let mut opens = Vec::new();
        let mut closes = HashMap::new();
        for line in log {
            let mut words = line.split_whitespace();
            match (words.next(), words.next()) {
                (Some("OPEN"), Some(id)) => {
                    let peer = words
                        .next()
                        .and_then(|peer| peer.rsplit(':').next())
                        .and_then(|port| port.parse().ok());
                    if let Some(peer) = peer {
                        opens.push((id.to_owned(), peer));
                    }
                }
                (Some("CLOSE"), Some(id)) => {
                    let fields: HashMap<&str, &str> =
                        words.filter_map(|word| word.split_once('=')).collect();
                    let number = |key| fields.get(key).and_then(|value| value.parse().ok());
                    if let (Some(to_daemon), Some(to_client), Some(end)) =
                        (number("to_daemon"), number("to_client"), fields.get("end"))
                    {
                        let close = Close {
                            to_daemon,
                            to_client,
                            end: (*end).to_owned(),
                        };
                        closes.insert(id.to_owned(), close);
                    }
                }
                _ => {}
            }
        }
        (opens, closes)
    }

    fn opened(label: &str) -> Seen {
        Seen::Opened(label.to_owned())
    }

    fn gone(label: &str, bytes: u64) -> Seen {
        Seen::ClientGone(label.to_owned(), bytes)
    }

    /// What the connection labelled so asked the stand-in for.
    fn mode_of(label: &str) -> &'static str {
        match label {
            "i2" => "close-now",
            "x1" | "x2" => "exchange-daemon-closes",
            "x3" | "x4" => "exchange-client-closes",
            _ => "hold",
        }
    }

    fn header(label: &str, mode: &str, bytes: u64) -> String {
        format!("TEST {label} {mode} {bytes}\n")
    }

    fn free_port() -> Result<u16, String> {
        let listener = StdTcpListener::bind((Ipv4Addr::LOCALHOST, 0)).map_err(text)?;
        Ok(listener.local_addr().map_err(text)?.port())
    }

    fn local_port(stream: &TcpStream) -> Result<u16, String> {
        Ok(stream.local_addr().map_err(text)?.port())
    }

    async fn port_open(port: u16) -> bool {
        let attempt = tokio::time::timeout(
            Duration::from_secs(1),
            TcpStream::connect((Ipv4Addr::LOCALHOST, port)),
        )
        .await;
        matches!(attempt, Ok(Ok(_)))
    }

    /// This machine's IPv4 addresses other than loopback, as `ifconfig` lists them.
    fn other_addresses() -> Vec<Ipv4Addr> {
        let Ok(output) = Command::new("ifconfig").output() else {
            return Vec::new();
        };
        String::from_utf8_lossy(&output.stdout)
            .lines()
            .filter_map(|line| line.trim_start().strip_prefix("inet "))
            .filter_map(|rest| rest.split_whitespace().next())
            .filter_map(|address| address.trim_start_matches("addr:").parse::<Ipv4Addr>().ok())
            .filter(|address| !address.is_loopback())
            .collect()
    }

    async fn open_test(
        port: u16,
        label: &str,
        mode: &str,
        bytes: u64,
    ) -> Result<TcpStream, String> {
        let mut stream = TcpStream::connect((Ipv4Addr::LOCALHOST, port))
            .await
            .map_err(|error| format!("connect: {error}"))?;
        stream
            .write_all(header(label, mode, bytes).as_bytes())
            .await
            .map_err(text)?;
        Ok(stream)
    }

    /// The client side of one exchange; returns its local port.
    async fn exchange_one(
        port: u16,
        label: &str,
        mode: &str,
        data: &Path,
        daemon: &Daemon,
    ) -> Result<u16, String> {
        let stream = open_test(port, label, mode, BIG).await?;
        let local = local_port(&stream)?;
        let (mut reader, mut writer) = stream.into_split();
        let sent = data.join(format!("{label}.up.sent"));
        let received = data.join(format!("{label}.down.recv"));
        if mode == "exchange-daemon-closes" {
            let (sending, receiving) = tokio::join!(
                send_random(&mut writer, BIG, &sent),
                receive_to_end(&mut reader, &received)
            );
            sending?;
            let got = receiving?;
            expect(got == BIG, format!("the end came after {got} bytes"))?;
            return Ok(local);
        }
        let (sending, receiving) = tokio::join!(
            send_random(&mut writer, BIG, &sent),
            receive_exactly(&mut reader, BIG, &received)
        );
        sending?;
        receiving?;
        drop((reader, writer));
        let gone = daemon
            .wait_for(Duration::from_secs(5), |seen| {
                seen.contains(&gone(label, BIG))
            })
            .await;
        expect(gone, "the stand-in did not see the client close")?;
        Ok(local)
    }

    /// Writes `bytes` random bytes to `to`, keeping a copy in `copy`.
    async fn send_random(
        to: &mut (impl AsyncWrite + Unpin),
        bytes: u64,
        copy: &Path,
    ) -> Result<(), String> {
        let mut random = std::fs::File::open("/dev/urandom").map_err(text)?;
        let mut file = std::fs::File::create(copy).map_err(text)?;
        let mut buffer = vec![0u8; CHUNK];
        let mut left = bytes;
        while left > 0 {
            let take = usize::try_from(left).map_or(CHUNK, |left| left.min(CHUNK));
            random.read_exact(&mut buffer[..take]).map_err(text)?;
            file.write_all(&buffer[..take]).map_err(text)?;
            to.write_all(&buffer[..take])
                .await
                .map_err(|error| format!("sending: {error}"))?;
            left -= take as u64;
        }
        Ok(())
    }

    /// Reads exactly `bytes` bytes from `from` into `copy`.
    async fn receive_exactly(
        from: &mut (impl AsyncRead + Unpin),
        bytes: u64,
        copy: &Path,
    ) -> Result<(), String> {
        let mut file = std::fs::File::create(copy).map_err(text)?;
        let mut buffer = vec![0u8; CHUNK];
        let mut left = bytes;
        while left > 0 {
            let take = usize::try_from(left).map_or(CHUNK, |left| left.min(CHUNK));
            let count = from
                .read(&mut buffer[..take])
                .await
                .map_err(|error| format!("receiving: {error}"))?;
            expect(count > 0, format!("the stream ended {left} bytes early"))?;
            file.write_all(&buffer[..count]).map_err(text)?;
            left -= count as u64;
        }
        Ok(())
    }

    /// Reads `from` to its end into `copy`; how many bytes came.
    async fn receive_to_end(
        from: &mut (impl AsyncRead + Unpin),
        copy: &Path,
    ) -> Result<u64, String> {
        let mut file = std::fs::File::create(copy).map_err(text)?;
        let mut buffer = vec![0u8; CHUNK];
        let mut total = 0;
        loop {
            let count = from
                .read(&mut buffer)
                .await
                .map_err(|error| format!("receiving: {error}"))?;
            if count == 0 {
                return Ok(total);
            }
            file.write_all(&buffer[..count]).map_err(text)?;
            total += count as u64;
        }
    }

    /// Reads and drops everything up to the end; how many bytes came.
    async fn count_to_end(from: &mut (impl AsyncRead + Unpin)) -> u64 {
        let mut buffer = vec![0u8; CHUNK];
        let mut total = 0;
        while let Ok(count) = from.read(&mut buffer).await {
            if count == 0 {
                break;
            }
            total += count as u64;
        }
        total
    }

    /// Stands in for `ssh -L <socket>:127.0.0.1:<port>`.
    async fn forward_to(listener: UnixListener, port: u16) {
        while let Ok((mut local, _)) = listener.accept().await {
            tokio::spawn(async move {
                if let Ok(mut remote) = TcpStream::connect((Ipv4Addr::LOCALHOST, port)).await {
                    let _ = tokio::io::copy_bidirectional(&mut local, &mut remote).await;
                }
            });
        }
    }

    async fn serve_daemon(listener: ipc::Listener, daemon: Arc<Daemon>) {
        loop {
            match listener.accept().await {
                Ok(stream) => {
                    let daemon = Arc::clone(&daemon);
                    tokio::spawn(async move { daemon_connection(stream, &daemon).await });
                }
                Err(_) => tokio::time::sleep(Duration::from_millis(10)).await,
            }
        }
    }

    async fn daemon_connection(mut stream: ipc::Stream, daemon: &Daemon) {
        let mut head = [0u8; 4];
        if stream.read_exact(&mut head).await.is_err() {
            return;
        }
        if &head == b"TEST" {
            if let Err(error) = test_connection(stream, daemon).await {
                eprintln!("stand-in daemon: {error}");
            }
        } else {
            handshake_connection(stream, head, daemon).await;
        }
    }

    async fn handshake_connection(stream: ipc::Stream, head: [u8; 4], daemon: &Daemon) {
        let mut parts = FramedParts::new::<Frame>(stream, FrameCodec::new());
        parts.read_buf = BytesMut::from(&head[..]);
        let mut connection = Framed::from_parts(parts);
        let hello = match connection.next().await {
            Some(Ok(frame)) => frame.decode_control::<ClientHello>(),
            _ => None,
        };
        let Some(Ok(ClientHello::Hello(hello))) = hello else {
            return;
        };
        let greeting = *lock(&daemon.greeting);
        let answer = match greeting {
            Greeting::Welcome => Some(ServerHello::Welcome(Welcome {
                protocol: PROTOCOL_VERSION,
                daemon_version: VERSION.to_owned(),
                pid: std::process::id(),
                profile: Profile::Dev,
                language: Language::En,
                outdated: false,
                busy: false,
                login: None,
            })),
            Greeting::Mismatch => Some(ServerHello::Mismatch(Mismatch {
                protocol: PROTOCOL_VERSION + 1,
                daemon_version: "9.9.9".to_owned(),
                busy: true,
            })),
            Greeting::Silent => None,
        };
        let mut requests = Vec::new();
        let mut open = match &answer {
            Some(answer) => send(&mut connection, answer).await.is_ok(),
            None => true,
        };
        while open {
            let Some(Ok(frame)) = connection.next().await else {
                break;
            };
            let Some(Ok(request)) = frame.decode_control::<Request>() else {
                continue;
            };
            requests.push(request.method.clone());
            if greeting == Greeting::Welcome {
                let outcome = if request.method == InstanceList::NAME {
                    Ok(accounts())
                } else {
                    Err(ApiError::invalid_request("not faked"))
                };
                open = send(&mut connection, &Response::new(request.id, outcome))
                    .await
                    .is_ok();
            }
        }
        daemon.record(Seen::Handshake {
            client: hello.client,
            requests,
        });
    }

    fn accounts() -> serde_json::Value {
        serde_json::json!([
            {"instance": {"name": "fake-one"}, "status": {"state": {"kind": "running"}}},
            {"instance": {"name": "fake-two"}, "status": {"state": {"kind": "stopped"}}},
        ])
    }

    async fn send(
        connection: &mut Framed<ipc::Stream, FrameCodec>,
        message: &impl Serialize,
    ) -> Result<(), String> {
        let frame = Frame::control(message).map_err(text)?;
        connection.send(frame).await.map_err(text)
    }

    /// A connection that began with `TEST`: the rest of its first line says what to do.
    async fn test_connection(mut stream: ipc::Stream, daemon: &Daemon) -> Result<(), String> {
        let mut line = Vec::new();
        loop {
            let byte = stream.read_u8().await.map_err(text)?;
            if byte == b'\n' {
                break;
            }
            line.push(byte);
            expect(line.len() < 200, "the first line is too long")?;
        }
        let line = String::from_utf8(line).map_err(text)?;
        let words: Vec<&str> = line.split_whitespace().collect();
        let [label, mode, bytes] = words[..] else {
            return Err(format!("unreadable first line {line:?}"));
        };
        let bytes: u64 = bytes.parse().map_err(text)?;
        daemon.record(opened(label));
        match mode {
            "exchange-daemon-closes" | "exchange-client-closes" => {
                let (mut reader, mut writer) = stream.into_split();
                let sent = daemon.data.join(format!("{label}.down.sent"));
                let received = daemon.data.join(format!("{label}.up.recv"));
                let (sending, receiving) = tokio::join!(
                    send_random(&mut writer, bytes, &sent),
                    receive_exactly(&mut reader, bytes, &received)
                );
                sending?;
                receiving?;
                if mode == "exchange-daemon-closes" {
                    drop((reader, writer));
                    daemon.record(Seen::Closed(label.to_owned()));
                } else {
                    let extra = count_to_end(&mut reader).await;
                    daemon.record(gone(label, bytes + extra));
                }
            }
            "hold" => {
                let count = count_to_end(&mut stream).await;
                daemon.record(gone(label, count));
            }
            "close-now" => {
                tokio::time::sleep(Duration::from_millis(200)).await;
                drop(stream);
                daemon.record(Seen::Closed(label.to_owned()));
            }
            other => return Err(format!("unknown mode {other:?}")),
        }
        Ok(())
    }
}
