//! The hub with an account's conversations all coming at once. The test plays Claude Code's side
//! and most of `attach` too: hundreds of programs of their own would measure this computer
//! instead.

use std::collections::HashMap;

use super::*;

/// As many as an account may hold, and as many as may wait of one conversation, and of one
/// server where they name no conversation.
const ALL: usize = 512;
const OF_ONE: usize = 32;
const OF_SERVER: usize = 128;

/// Read by Python before the script: names on stderr each time the script waits. With `HURRY`
/// set, the clock moves on instead.
const CLOCK: &str = r#"
import os, sys, time
sleep, monotonic, skipped = time.sleep, time.monotonic, [0.0]
def wait(seconds):
    sys.stderr.write("waits %s\n" % seconds)
    sys.stderr.flush()
    if "HURRY" in os.environ:
        skipped[0] += seconds
    else:
        sleep(seconds)
time.sleep = wait
time.monotonic = lambda: monotonic() + skipped[0]
"#;

/// A crowd takes more files than macOS allows a program at first.
fn ready() -> TestResult<bool> {
    cm_platform::raise_open_file_limit()?;
    Ok(has_python())
}

/// A local client that has said `request` to the hub.
fn client(home: &Path, request: &Value) -> TestResult<UnixStream> {
    let mut client = silent_client(home)?;
    writeln!(client, "{request}")?;
    Ok(client)
}

fn silent_client(home: &Path) -> TestResult<UnixStream> {
    let client = unix_client(&home.join(".cache/cm-mcp/hub.sock"))?;
    client.set_nonblocking(false)?;
    client.set_read_timeout(Some(WAIT))?;
    Ok(client)
}

/// `connect` of the conversation of the Claude Code that runs as `pid`.
fn connect(home: &Path, pid: usize) -> TestResult<UnixStream> {
    connect_from(home, pid, "/")
}

fn connect_from(home: &Path, pid: usize, cwd: &str) -> TestResult<UnixStream> {
    let request = json!({"connect": "user:echo", "cwd": cwd, "caller": {"pid": pid}});
    client(home, &request)
}

fn answer(client: &UnixStream) -> TestResult<Value> {
    let mut line = String::new();
    BufReader::new(client).read_line(&mut line)?;
    Ok(serde_json::from_str(&line)?)
}

/// What the hub asks the host for `count` connections, by the pid of who wants them.
fn asked(hub: &Hub, count: usize) -> TestResult<HashMap<u64, Vec<Value>>> {
    let mut asked: HashMap<u64, Vec<Value>> = HashMap::new();
    for _ in 0..count {
        let open = hub.output.json()?;
        let pid = open["caller"]["pid"].as_u64().ok_or("caller")?;
        asked.entry(pid).or_default().push(open);
    }
    Ok(asked)
}

/// Sends a line through a connection carried by [`echo`] and closes it.
fn is_carried(mut client: &UnixStream, line: &str) -> TestResult {
    writeln!(client, "{line}")?;
    client.shutdown(Shutdown::Write)?;
    let mut said = String::new();
    client.read_to_string(&mut said)?;
    assert_eq!(said, format!("{}\n", line.to_ascii_uppercase()));
    Ok(())
}

/// The script as a program of its own, started with `options` of Python's, and what it says on
/// stderr.
fn program(
    home: &Path,
    options: &[&str],
    arguments: &[&str],
    variables: &[(&str, &Path)],
) -> TestResult<(Child, Lines)> {
    let mut command = Command::new("python3");
    command.args(options).arg(script()).args(arguments);
    command.env("HOME", home).envs(variables.iter().copied());
    command.stdin(Stdio::piped()).stdout(Stdio::piped());
    let mut child = spawn_std_child(command.stderr(Stdio::piped()))?;
    let said = Lines::of(child.stderr.take().ok_or("stderr")?);
    Ok((child, said))
}

/// The script with [`CLOCK`].
fn timed(home: &Path, arguments: &[&str], is_hurried: bool) -> TestResult<(Child, Lines)> {
    let clock = home.join("clock");
    std::fs::create_dir_all(&clock)?;
    std::fs::write(clock.join("sitecustomize.py"), CLOCK)?;
    let variables = [("PYTHONPATH", clock.as_path()), ("HURRY", Path::new("1"))];
    let count = if is_hurried { 2 } else { 1 };
    program(home, &[], arguments, &variables[..count])
}

/// All that a program said until it ended.
fn everything(said: &Lines) -> Vec<String> {
    said.0.iter().collect()
}

/// A hub that gets no turn until this drops: whoever comes waits at its door.
struct HeldUp {
    pid: String,
}

impl HeldUp {
    fn new(hub: &Hub) -> TestResult<Self> {
        let held_up = Self {
            pid: hub.child.id().to_string(),
        };
        held_up.signal("-STOP")?;
        Ok(held_up)
    }

    fn signal(&self, name: &str) -> TestResult {
        let mut kill = Command::new("kill");
        let output = cm_platform::std_child_output(kill.args([name, &self.pid]))?;
        assert!(output.status.success());
        Ok(())
    }
}

impl Drop for HeldUp {
    fn drop(&mut self) {
        let _ = self.signal("-CONT");
    }
}

/// The hub's door with nobody inside, filled by clients that say nothing.
fn fill_the_door(home: &Path) -> TestResult<Vec<UnixStream>> {
    let path = home.join(".cache/cm-mcp/hub.sock");
    // Linux lets one more than this wait and has the next one stand there for good; macOS turns
    // away the first that is too many.
    let door = match std::fs::read_to_string("/proc/sys/net/core/somaxconn") {
        Ok(most) => most.trim().parse::<usize>()?.min(2 * ALL),
        Err(_) => usize::MAX,
    };
    let mut crowd = Vec::new();
    while crowd.len() <= door {
        match UnixStream::connect(&path) {
            Ok(client) => crowd.push(client),
            Err(error) if error.kind() == std::io::ErrorKind::ConnectionRefused => break,
            Err(error) => return Err(error.into()),
        }
    }
    Ok(crowd)
}

#[test]
fn all_that_an_account_may_hold_wait_and_are_handed_over_at_once() -> TestResult {
    if !ready()? {
        return Ok(());
    }
    let home = tempfile::tempdir()?;
    let hub = Hub::start(home.path())?;
    // 64 conversations with eight servers each.
    let mut clients = Vec::new();
    for index in 0..ALL {
        let cwd = format!("/{index}");
        clients.push(connect_from(home.path(), 1000 + index % 64, &cwd)?);
    }
    let asked = asked(&hub, ALL)?;
    assert_eq!(asked.len(), 64);
    assert!(asked.values().all(|opens| opens.len() == 8));
    let refused = answer(&connect(home.path(), 2000)?)?;
    assert_eq!(
        refused,
        json!({"error": "too many connections are waiting"})
    );

    // Each is handed over while the hub still holds all the others: two files for each. The real
    // program carries some of them.
    let mut attaching = Vec::new();
    let mut carried = Vec::new();
    for open in asked.values().flatten() {
        let cwd = open["cwd"].as_str().ok_or("cwd")?;
        let index: usize = cwd.trim_start_matches('/').parse()?;
        if [0, 255, 511].contains(&index) {
            let program = attach_echo(home.path(), &open["open"], &open["nonce"])?;
            carried.push((index, program));
        } else {
            let claim = json!({"attach": open["open"], "nonce": open["nonce"]});
            attaching.push(client(home.path(), &claim)?);
        }
    }
    for attach in &mut attaching {
        attach.read_exact(&mut [0])?;
    }
    for mut attach in attaching {
        attach.write_all(&[1])?;
    }
    for client in &clients {
        assert_eq!(answer(client)?, json!({"ok": true}));
    }
    // Everyone's own.
    assert_eq!(carried.len(), 3);
    for (index, mut program) in carried {
        is_carried(&clients[index], &format!("this is {index}"))?;
        assert!(wait(&mut program)?.success());
    }
    // Their places are free again.
    let _next = connect(home.path(), 2000)?;
    assert_eq!(hub.output.json()?["caller"]["pid"], 2000);
    assert!(hub.stop()?.success());
    Ok(())
}

/// `connect` and `attach` are there once for each connection, so what only the hub needs would be
/// in memory hundreds of times over.
#[test]
fn only_the_hub_loads_what_only_the_hub_needs() -> TestResult {
    if !ready()? {
        return Ok(());
    }
    let home = tempfile::tempdir()?;
    let hub = Hub::start(home.path())?;
    // Names each module on stderr, and loads none that the script does not ask for.
    let options = ["-I", "-S", "-X", "importtime"];
    let (mut client, client_said) = program(home.path(), &options, &["connect", "user:echo"], &[])?;
    let open = hub.output.json()?;
    let nonce = open["nonce"].as_str().ok_or("nonce")?;
    let arguments = ["attach", &open["open"].to_string(), nonce];
    let (attach, attach_said) = program(home.path(), &options, &arguments, &[])?;
    let mut attach = echo(attach)?;
    let mut input = client.stdin.take().ok_or("client stdin")?;
    writeln!(input, "to the end")?;
    drop(input);
    let output = Lines::of(client.stdout.take().ok_or("client stdout")?);
    assert_eq!(output.next()?, "TO THE END");
    assert!(wait(&mut client)?.success());
    assert!(wait(&mut attach)?.success());

    for said in [client_said, attach_said] {
        let said = everything(&said);
        let modules: Vec<&str> = said
            .iter()
            .filter_map(|line| line.rsplit('|').next())
            .map(str::trim)
            .collect();
        assert!(modules.contains(&"threading"), "{said:?}");
        for heavy in [
            "asyncio",
            "hashlib",
            "hmac",
            "random",
            "secrets",
            "subprocess",
        ] {
            assert!(!modules.contains(&heavy), "{heavy} is loaded");
        }
    }
    assert!(hub.stop()?.success());
    Ok(())
}

#[test]
fn all_that_came_while_the_hub_was_held_up_are_heard() -> TestResult {
    if !ready()? {
        return Ok(());
    }
    let home = tempfile::tempdir()?;
    let hub = Hub::start(home.path())?;
    // More than may keep silent, fewer than any system lets wait at the door.
    let held_up = HeldUp::new(&hub)?;
    let mut clients = Vec::new();
    for index in 0..100 {
        clients.push(connect(home.path(), 1000 + index)?);
    }
    drop(held_up);
    assert_eq!(asked(&hub, 100)?.len(), 100);
    assert!(hub.stop()?.success());
    Ok(())
}

#[test]
fn a_program_that_finds_the_door_full_comes_in_later() -> TestResult {
    if !ready()? {
        return Ok(());
    }
    let home = tempfile::tempdir()?;
    let hub = Hub::start(home.path())?;
    let held_up = HeldUp::new(&hub)?;
    let _crowd = fill_the_door(home.path())?;
    let (mut late, said) = timed(home.path(), &["connect", "user:late"], false)?;
    // On macOS a full door is like none.
    let pause = if cfg!(target_os = "linux") {
        "waits 0.1"
    } else {
        "waits 0.25"
    };
    assert_eq!(said.next()?, pause);
    drop(held_up);
    let open = hub.output.json()?;
    assert_eq!(open["server"], "user:late");
    assert!(hub.stop()?.success());
    // The hub is gone, and with it what the program waited for.
    assert!(!wait(&mut late)?.success());
    Ok(())
}

#[cfg(target_os = "linux")]
#[test]
fn a_connection_is_handed_over_though_the_door_was_full() -> TestResult {
    if !ready()? {
        return Ok(());
    }
    let home = tempfile::tempdir()?;
    let hub = Hub::start(home.path())?;
    let client = connect(home.path(), 1000)?;
    let open = hub.output.json()?;
    let held_up = HeldUp::new(&hub)?;
    let _crowd = fill_the_door(home.path())?;
    let nonce = open["nonce"].as_str().ok_or("nonce")?;
    let arguments = ["attach", &open["open"].to_string(), nonce];
    let (attach, said) = timed(home.path(), &arguments, false)?;
    let mut attach = echo(attach)?;
    assert_eq!(said.next()?, "waits 0.1");
    drop(held_up);
    assert_eq!(answer(&client)?, json!({"ok": true}));
    is_carried(&client, "through")?;
    assert!(wait(&mut attach)?.success());
    assert!(hub.stop()?.success());
    Ok(())
}

/// No other hub would know its connection.
#[test]
fn a_connection_whose_hub_is_gone_is_given_up_at_once() -> TestResult {
    if !ready()? {
        return Ok(());
    }
    let home = tempfile::tempdir()?;
    let nonce = "0".repeat(32);
    let (mut attach, said) = timed(home.path(), &["attach", "1", &nonce], false)?;
    assert!(!wait(&mut attach)?.success());
    let said = everything(&said);
    assert_eq!(said.len(), 1, "{said:?}");
    assert!(said[0].starts_with("cm-mcp: cannot reach the hub"));
    Ok(())
}

#[test]
fn one_that_never_comes_in_says_why() -> TestResult {
    if !ready()? {
        return Ok(());
    }
    // How often it waited, how long each time, and what it said in the end.
    let outcome = |home: &Path| -> TestResult<(usize, String, String)> {
        let (mut client, said) = timed(home, &["connect", "user:echo"], true)?;
        assert!(!wait(&mut client)?.success());
        let mut said = everything(&said);
        let reason = said.pop().ok_or("silence")?;
        let waits = said.len();
        said.dedup();
        assert_eq!(said.len(), 1, "{said:?}");
        Ok((waits, said.remove(0), reason))
    };
    let home = tempfile::tempdir()?;
    let (waits, pause, reason) = outcome(home.path())?;
    assert_eq!(pause, "waits 0.25");
    assert!((70..=80).contains(&waits), "it waited {waits} times");
    assert_eq!(
        reason,
        "cm-mcp: Claude Manager's MCP bridge is not running in this account"
    );
    if cfg!(target_os = "linux") {
        let hub = Hub::start(home.path())?;
        let held_up = HeldUp::new(&hub)?;
        let _crowd = fill_the_door(home.path())?;
        let (waits, pause, reason) = outcome(home.path())?;
        assert_eq!(pause, "waits 0.1");
        assert!((150..=201).contains(&waits), "it waited {waits} times");
        assert_eq!(
            reason,
            "cm-mcp: Claude Manager's MCP bridge has too many connections waiting; try again"
        );
        drop(held_up);
        assert!(hub.stop()?.success());
    }
    Ok(())
}

#[test]
fn silent_clients_keep_nobody_out() -> TestResult {
    if !ready()? {
        return Ok(());
    }
    let home = tempfile::tempdir()?;
    let hub = Hub::start(home.path())?;
    let mut silent = Vec::new();
    for _ in 0..200 {
        silent.push(silent_client(home.path())?);
    }
    let started = Instant::now();
    let _client = connect(home.path(), 1000)?;
    assert_eq!(hub.output.json()?["caller"]["pid"], 1000);
    assert!(started.elapsed() < Duration::from_secs(5), "it had to wait");
    // The latest of them may still speak up.
    let mut late = silent.pop().ok_or("a silent client")?;
    writeln!(
        late,
        "{}",
        json!({"connect": "user:echo", "cwd": "/", "caller": {"pid": 1001}})
    )?;
    assert_eq!(hub.output.json()?["caller"]["pid"], 1001);
    assert!(hub.stop()?.success());
    Ok(())
}

#[test]
fn one_conversation_that_keeps_coming_leaves_room_for_the_others() -> TestResult {
    if !ready()? {
        return Ok(());
    }
    let home = tempfile::tempdir()?;
    let mut hub = Hub::start(home.path())?;
    let mut clients = Vec::new();
    for _ in 0..ALL {
        clients.push(connect(home.path(), 1000)?);
    }
    let waiting = asked(&hub, OF_ONE)?;
    let refused = json!({"error": "too many connections of this conversation are waiting"});
    for client in &clients[OF_ONE..] {
        assert_eq!(answer(client)?, refused);
    }
    let _others = (0..40)
        .map(|index| connect(home.path(), 2000 + index))
        .collect::<TestResult<Vec<_>>>()?;
    assert_eq!(asked(&hub, 40)?.len(), 40);

    // One of its own answered makes room for one more of it.
    hub.send(json!({"reject": waiting[&1000][0]["open"], "reason": "done"}))?;
    assert_eq!(answer(&clients[0])?, json!({"error": "done"}));
    let _again = connect(home.path(), 1000)?;
    assert_eq!(hub.output.json()?["caller"]["pid"], 1000);

    // The conversations with Codex all come from its one process, each by a name of its own.
    let of_codex = |index: usize| {
        let name = format!("00000000-0000-4000-8000-{index:012}");
        let caller = json!({"pid": 3000, "conversation": name});
        let request = json!({"connect": "user:echo", "cwd": "/", "caller": caller});
        client(home.path(), &request)
    };
    let _first = (0..OF_ONE)
        .map(|_| of_codex(1))
        .collect::<TestResult<Vec<_>>>()?;
    assert_eq!(asked(&hub, OF_ONE)?[&3000].len(), OF_ONE);
    assert_eq!(answer(&of_codex(1)?)?, refused);
    let _second = of_codex(2)?;
    let conversation = &hub.output.json()?["caller"]["conversation"];
    assert_eq!(conversation, "00000000-0000-4000-8000-000000000002");
    assert!(hub.stop()?.success());
    Ok(())
}

/// Forwarded ports name no conversation, nor does what Codex starts for none in particular.
#[test]
fn one_server_that_keeps_being_asked_for_leaves_room_for_the_conversations() -> TestResult {
    if !ready()? {
        return Ok(());
    }
    let home = tempfile::tempdir()?;
    let mut hub = Hub::start(home.path())?;
    let wanted = ["user:web", "user:other"].map(|server| json!({"server": server, "port": 0}));
    hub.send(json!({"listen": wanted}))?;
    let listening = hub.output.json()?;
    let visit = |server: &str| -> TestResult<TcpStream> {
        let port = listening["listening"][server].as_u64().ok_or("port")?;
        let client = TcpStream::connect(("127.0.0.1", u16::try_from(port)?))?;
        client.set_read_timeout(Some(WAIT))?;
        Ok(client)
    };
    let mut clients = Vec::new();
    for _ in 0..OF_SERVER {
        clients.push(visit("user:web")?);
        assert_eq!(hub.output.json()?["server"], "user:web");
    }
    assert_eq!(visit("user:web")?.read(&mut [0])?, 0);
    let nobody = client(home.path(), &json!({"connect": "user:web", "cwd": "/"}))?;
    assert_eq!(
        answer(&nobody)?,
        json!({"error": "too many connections to this server are waiting"})
    );

    // Another server has places of its own, and the conversations all of theirs.
    let mut other = visit("user:other")?;
    let open = hub.output.json()?;
    assert_eq!(open["server"], "user:other");
    hub.send(json!({"reject": open["open"], "reason": "done"}))?;
    assert_eq!(other.read(&mut [0])?, 0);
    let conversations = (0..64 * 6)
        .map(|index| connect(home.path(), 1000 + index % 64))
        .collect::<TestResult<Vec<_>>>()?;
    assert_eq!(asked(&hub, conversations.len())?.len(), 64);
    assert!(hub.stop()?.success());
    Ok(())
}
