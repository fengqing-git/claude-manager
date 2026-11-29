//! The `ssh` tools against a real Windows server (Microsoft's OpenSSH, any default shell):
//! the platform is told apart, commands run in PowerShell with UTF-8 output, exit codes,
//! folders and input; jobs and timed-out commands end with their whole process tree; files
//! and folders go both ways with checksums, also through the account's Linux.
//!
//! Everything the test makes on the server is under `%TEMP%\cm-ssh-test-<random>` and
//! removed at the end; processes are only ever ended by their exact pid. Point it at a server
//! that already accepts a key (passed only as a file path, read into memory), with its host
//! key line:
//!
//! ```sh
//! WINDOWS_SSH_TARGET=user@host WINDOWS_SSH_KEY=~/.ssh/id_ed25519 \
//! WINDOWS_SSH_HOST_KEY="$(ssh-keyscan -t ed25519 host 2>/dev/null | cut -d' ' -f2-)" \
//! TMPDIR=/private/tmp/cmssh/ cargo test -p cm-daemon --lib ssh_windows -- --ignored --nocapture
//! ```
#![cfg(unix)]

use std::sync::Arc;
use std::time::Duration;

use bytes::Bytes;
use cm_platform::MemoryStore;
use cm_proto::{NewSshServer, SshAuthInput, SshRoute, TestSshServer};
use serde_json::{Value, json};
use tokio::sync::mpsc;
use tokio_util::sync::CancellationToken;

use super::pipe::testing::{self, Program};
use super::tests::{FakeLinux, NONCE, fixture, line, say};
use super::*;
use crate::events::EventBus;
use crate::ssh_servers::SshServers;

const SERVER: &str = "win";

struct Target {
    user: String,
    host: String,
    port: u16,
    key: String,
    host_key: String,
}

fn target() -> Target {
    let wanted = |name: &str| std::env::var(name).unwrap_or_else(|_| panic!("set {name}"));
    let target = wanted("WINDOWS_SSH_TARGET");
    let (user, address) = target.split_once('@').expect("user@host");
    let (host, port) = match address.rsplit_once(':') {
        Some((host, port)) => (host.to_owned(), port.parse().unwrap()),
        None => (address.to_owned(), 22),
    };
    let key = wanted("WINDOWS_SSH_KEY");
    let key = match key.strip_prefix("~/") {
        Some(rest) => format!("{}/{rest}", wanted("HOME")),
        None => key,
    };
    Target {
        user: user.to_owned(),
        host,
        port,
        key,
        host_key: wanted("WINDOWS_SSH_HOST_KEY"),
    }
}

async fn send(attach: &Program, id: u64, tool: &str, arguments: Value) {
    let request = json!({"jsonrpc": "2.0", "id": id, "method": "tools/call",
        "params": {"name": tool, "arguments": arguments}});
    attach
        .writes
        .send(Bytes::from(format!("{request}\n")))
        .await
        .unwrap();
}

async fn answer(attach: &mut Program, id: u64) -> (bool, Value) {
    let Some(ToGuest::Data(bytes)) = attach.reads.recv().await else {
        panic!("expected an answer");
    };
    let answer: Value = serde_json::from_slice(&bytes).unwrap();
    assert_eq!(answer["id"], id, "{answer}");
    let text = answer["result"]["content"][0]["text"].as_str().unwrap();
    let is_error = answer["result"]["isError"].as_bool().unwrap();
    let body = serde_json::from_str(text).unwrap_or_else(|_| json!(text));
    (is_error, body)
}

struct Calls {
    attach: Program,
    next: u64,
}

impl Calls {
    async fn try_call(&mut self, tool: &str, arguments: Value) -> (bool, Value) {
        self.next += 1;
        send(&self.attach, self.next, tool, arguments).await;
        let (is_error, body) = answer(&mut self.attach, self.next).await;
        println!("{tool}: {body}");
        (is_error, body)
    }

    async fn call(&mut self, tool: &str, arguments: Value) -> Value {
        let (is_error, body) = self.try_call(tool, arguments).await;
        assert!(!is_error, "{tool}: {body}");
        body
    }

    async fn run(&mut self, command: &str) -> Value {
        self.call("run", json!({"server": SERVER, "command": command}))
            .await
    }

    /// How many of `pids` are still running on the server.
    async fn running(&mut self, pids: &[u64]) -> u64 {
        let list = pids
            .iter()
            .map(u64::to_string)
            .collect::<Vec<_>>()
            .join(",");
        let found = self
            .run(&format!(
                "@(Get-Process -Id {list} -ErrorAction SilentlyContinue).Count"
            ))
            .await;
        found["stdout"].as_str().unwrap().trim().parse().unwrap()
    }
}

/// `name:<number>` from a line of `text`.
fn number_after(text: &str, name: &str) -> u64 {
    let start = text
        .find(&format!("{name}:"))
        .unwrap_or_else(|| panic!("{name} in {text}"))
        + name.len()
        + 1;
    text[start..]
        .chars()
        .take_while(char::is_ascii_digit)
        .collect::<String>()
        .parse()
        .unwrap()
}

#[tokio::test(flavor = "multi_thread")]
#[ignore = "needs a Windows SSH server; see the top of this file"]
async fn the_tools_work_against_a_real_windows_server() {
    let target = target();
    let fixture = fixture().await;
    let servers = SshServers::new(
        fixture.store.clone(),
        Arc::new(MemoryStore::new()),
        EventBus::new(),
        fixture.home.join("instances"),
        fixture.home.clone(),
    );
    fixture.host.bind_ssh(Arc::clone(&servers));
    let server = servers
        .add(NewSshServer {
            name: SERVER.into(),
            host: target.host.clone(),
            port: target.port,
            user: target.user.clone(),
            auth: SshAuthInput::KeyFile {
                path: target.key.clone(),
                passphrase: None,
            },
            route: SshRoute::Direct,
            host_key: Some(target.host_key.clone()),
            note: "the Windows test PC".into(),
            accounts: vec![fixture.sharing],
        })
        .await
        .unwrap();
    let tested = servers
        .test(TestSshServer {
            server: Some(server.id),
            draft: None,
            accept_host_key: None,
        })
        .await
        .unwrap();
    println!("test: {tested:?}");
    assert!(tested.is_ok, "{tested:?}");
    assert!(
        tested
            .system
            .as_deref()
            .unwrap_or_default()
            .contains("Windows"),
        "{tested:?}"
    );

    let bridge = AccountBridge::new(fixture.sharing);
    let (pipe, mut hub) = testing::pipe();
    let (programs, mut started) = mpsc::unbounded_channel();
    let launcher: Arc<dyn Launcher> = Arc::new(FakeLinux(programs));
    let connections = CancellationToken::new();
    let serving = tokio::spawn(serve(
        pipe,
        Arc::clone(&bridge),
        Arc::clone(&fixture.host),
        launcher,
        connections.clone(),
    ));
    say(&hub, json!({"ready": 1})).await;
    let cwd = fixture.repo.to_str().unwrap().to_owned();
    say(
        &hub,
        json!({"open": 1, "nonce": NONCE, "server": crate::ssh_servers::SERVER_ID, "cwd": cwd}),
    )
    .await;
    let attach = loop {
        tokio::select! {
            opened = started.recv() => break opened.unwrap().1,
            message = line(&mut hub) => {
                assert!(message.get("reject").is_none(), "{message}");
                say(&hub, json!({"listening": {}})).await;
            }
        }
    };
    let mut calls = Calls { attach, next: 0 };

    let listed = calls.call("servers", json!({})).await;
    assert_eq!(listed["servers"][0]["os"], "windows", "{listed}");
    assert_eq!(listed["servers"][0]["shell"], "powershell", "{listed}");

    // A folder of our own on the server, with a space, brackets and Chinese in its name.
    let made = calls
        .run("$d = Join-Path $env:TEMP ('cm-ssh-test-' + [Guid]::NewGuid().ToString('N').Substring(0, 8)); New-Item -ItemType Directory -Path (Join-Path $d '工作 [1] folder') | Out-Null; $d.Replace('\\', '/')")
        .await;
    let root = made["stdout"].as_str().unwrap().trim().to_owned();
    assert!(root.contains("cm-ssh-test-"), "{made}");
    let work = format!("{root}/工作 [1] folder");

    let ran = calls.run("whoami").await;
    assert_eq!(ran["exit_code"], 0);
    assert_eq!(ran["shell"], "powershell");
    assert!(
        ran["stdout"]
            .as_str()
            .unwrap()
            .to_lowercase()
            .contains(&target.user.to_lowercase())
    );
    let home = calls.run("(Get-Location).Path").await;
    assert!(
        home["stdout"]
            .as_str()
            .unwrap()
            .to_lowercase()
            .contains(&target.user.to_lowercase()),
        "commands start in the home folder: {home}"
    );
    let chinese = calls
        .run("Write-Output '中文輸出 ✓'; cmd /c echo 中文cmd; [Console]::Error.WriteLine('錯誤')")
        .await;
    assert_eq!(chinese["stdout"], "中文輸出 ✓\r\n中文cmd\r\n");
    assert_eq!(chinese["stderr"], "錯誤\r\n");
    let failed = calls.run("Write-Output before; cmd /c exit 7").await;
    assert_eq!(failed["exit_code"], 7);
    assert_eq!(failed["stdout"], "before\r\n");
    let cmdlet = calls.run("Get-Item C:/does/not/exist").await;
    assert_eq!(cmdlet["exit_code"], 1);
    let error = cmdlet["stderr"].as_str().unwrap();
    assert!(error.contains("At line:1 char:1"), "{error}");
    assert!(!error.contains("CLIXML"), "{error}");
    let exited = calls.run("Write-Output a; exit 3; Write-Output b").await;
    assert_eq!(
        (&exited["exit_code"], &exited["stdout"]),
        (&json!(3), &json!("a\r\n"))
    );
    let broken = calls.run("Get-Item (").await;
    assert_eq!(broken["exit_code"], 1);
    assert!(broken["stderr"].as_str().unwrap().contains("At line:1"));
    let cmd = calls.run("cmd /c \"echo %OS% & ver\"").await;
    assert!(
        cmd["stdout"].as_str().unwrap().starts_with("Windows_NT"),
        "{cmd}"
    );
    let listing = calls
        .call(
            "run",
            json!({"server": SERVER, "command": "New-Item -ItemType File -Name 'it''s 中文.txt' | Out-Null; (Get-Location).Path; Get-ChildItem -Name", "cwd": work}),
        )
        .await;
    let text = listing["stdout"].as_str().unwrap();
    assert!(
        text.contains("工作 [1] folder") && text.contains("it's 中文.txt"),
        "{listing}"
    );
    let missing = calls
        .call(
            "run",
            json!({"server": SERVER, "command": "Write-Output ran", "cwd": "C:/does/not/exist"}),
        )
        .await;
    assert_eq!(
        (&missing["exit_code"], &missing["stdout"]),
        (&json!(1), &json!(""))
    );
    assert!(
        missing["stderr"]
            .as_str()
            .unwrap()
            .starts_with("Cannot find path"),
        "{missing}"
    );
    let typed = calls
        .call(
            "run",
            json!({"server": SERVER, "command": "$t = [Console]::In.ReadToEnd(); \"read [$t]\"", "stdin": "輸入 typed"}),
        )
        .await;
    assert_eq!(typed["stdout"], "read [輸入 typed]\r\n");
    let native_input = calls
        .call(
            "run",
            json!({"server": SERVER, "command": "findstr /n .", "stdin": "one\n二\n"}),
        )
        .await;
    assert_eq!(native_input["stdout"], "1:one\n2:二\n");
    // Longer than cmd.exe's line: the command goes ahead of the input.
    let long = format!(
        "$x = '{}'\n$x.Length\n[Console]::In.ReadToEnd()",
        "y".repeat(9000)
    );
    let ran_long = calls
        .call(
            "run",
            json!({"server": SERVER, "command": long, "stdin": "after", "cwd": work}),
        )
        .await;
    assert_eq!(ran_long["stdout"], "9000\r\nafter\r\n", "{ran_long}");

    // Out of time: PowerShell and what it started end together.
    let timed_out = calls
        .call(
            "run",
            json!({"server": SERVER, "command": "\"ps:$PID\"; $p = Start-Process -PassThru -NoNewWindow ping -ArgumentList '-n','300','127.0.0.1'; \"child:$($p.Id)\"; ping -n 300 127.0.0.1 > $null", "timeout_ms": 4000}),
        )
        .await;
    assert_eq!(timed_out["timed_out"], true);
    let text = timed_out["stdout"].as_str().unwrap();
    let pids = [number_after(text, "ps"), number_after(text, "child")];
    tokio::time::sleep(Duration::from_secs(3)).await;
    assert_eq!(calls.running(&pids).await, 0, "{pids:?}");

    // A background job, its output, and stopping its whole tree. Not in `work`: Windows
    // PowerShell's own Start-Process fails in a folder whose name has brackets.
    let job = calls
        .call(
            "job_start",
            json!({"server": SERVER, "command": "\"ps:$PID\"; $p = Start-Process -PassThru -NoNewWindow ping -ArgumentList '-n','300','127.0.0.1'; \"child:$($p.Id)\"; while ($true) { 'tick'; Start-Sleep -Milliseconds 300 }", "cwd": root}),
        )
        .await;
    assert_eq!(job["shell"], "powershell");
    let id = job["job"].as_str().unwrap().to_owned();
    let mut output = String::new();
    for _ in 0..10 {
        let read = calls
            .call(
                "job_read",
                json!({"job": id, "offset": output.len(), "wait_ms": 3000}),
            )
            .await;
        output.push_str(read["output"].as_str().unwrap());
        if output.contains("tick") && output.contains("child:") {
            break;
        }
    }
    let pids = [number_after(&output, "ps"), number_after(&output, "child")];
    assert_eq!(calls.running(&pids).await, 2);
    let stopped = calls
        .call("job_signal", json!({"job": id, "signal": "TERM"}))
        .await;
    assert_eq!(stopped["state"], "exited", "{stopped}");
    assert_eq!(calls.running(&pids).await, 0, "{pids:?}");

    // A job on a terminal.
    let pty = calls
        .call(
            "job_start",
            json!({"server": SERVER, "command": "'pty 中文 ok'; Start-Sleep -Milliseconds 500", "pty": true}),
        )
        .await;
    let pty_id = pty["job"].as_str().unwrap().to_owned();
    let mut pty_output = String::new();
    for _ in 0..10 {
        let read = calls
            .call(
                "job_read",
                json!({"job": pty_id, "offset": pty_output.len(), "wait_ms": 3000}),
            )
            .await;
        pty_output.push_str(read["output"].as_str().unwrap());
        if read["state"] == "exited" {
            break;
        }
    }
    assert!(pty_output.contains("pty 中文 ok"), "{pty_output:?}");
    assert!(!pty_output.contains("cm-pid:"), "{pty_output:?}");

    // Files and folders between a shared folder (on this computer) and the server.
    std::fs::write(fixture.repo.join("upload.txt"), "共享的檔案 shared file\n").unwrap();
    let remote_file = format!("{work}/up.txt");
    let uploaded = calls
        .call(
            "upload",
            json!({"server": SERVER, "source": "upload.txt", "destination": remote_file.replace('/', "\\"), "verify": true}),
        )
        .await;
    assert_eq!(uploaded["state"], "done", "{uploaded}");
    // Again onto the existing file.
    let replaced = calls
        .call(
            "upload",
            json!({"server": SERVER, "source": "upload.txt", "destination": remote_file, "verify": true}),
        )
        .await;
    assert_eq!(replaced["state"], "done", "{replaced}");
    let downloaded = calls
        .call(
            "download",
            json!({"server": SERVER, "source": remote_file, "destination": "back.txt", "verify": true}),
        )
        .await;
    assert_eq!(downloaded["state"], "done", "{downloaded}");
    assert_eq!(
        std::fs::read_to_string(fixture.repo.join("back.txt")).unwrap(),
        "共享的檔案 shared file\n"
    );

    let tree = fixture.repo.join("tree");
    std::fs::create_dir_all(tree.join("sub/深")).unwrap();
    std::fs::write(tree.join("a.txt"), "a").unwrap();
    std::fs::write(tree.join("sub/深/中文 名.txt"), "深層").unwrap();
    let big: Vec<u8> = (0..70 * 1024 * 1024u32).map(|i| (i % 251) as u8).collect();
    std::fs::write(tree.join("sub/big.bin"), &big).unwrap();
    let uploaded = calls
        .call(
            "upload",
            json!({"server": SERVER, "source": "tree", "destination": work, "verify": true}),
        )
        .await;
    let uploaded = finish(&mut calls, uploaded).await;
    assert_eq!(uploaded["files"], 3, "{uploaded}");
    let downloaded = calls
        .call(
            "download",
            json!({"server": SERVER, "source": format!("{work}/tree"), "destination": "tree-back", "verify": true}),
        )
        .await;
    let downloaded = finish(&mut calls, downloaded).await;
    assert_eq!(downloaded["files"], 3, "{downloaded}");
    assert_eq!(
        std::fs::read(fixture.repo.join("tree-back/sub/深/中文 名.txt")).unwrap(),
        "深層".as_bytes()
    );
    assert_eq!(
        std::fs::read(fixture.repo.join("tree-back/sub/big.bin")).unwrap(),
        big
    );

    // Sync: one changed file up, compared by checksum; an extra one deleted.
    std::fs::write(tree.join("a.txt"), "b").unwrap();
    std::fs::remove_file(tree.join("sub/big.bin")).unwrap();
    let synced = calls
        .call(
            "sync",
            json!({"server": SERVER, "direction": "up", "source": "tree", "destination": format!("{work}/tree"), "checksum": true, "delete": true}),
        )
        .await;
    let synced = finish(&mut calls, synced).await;
    assert_eq!(
        (&synced["copied"], &synced["deleted"]),
        (&json!(1), &json!(1)),
        "{synced}"
    );
    let planned = calls
        .call(
            "sync",
            json!({"server": SERVER, "direction": "down", "source": format!("{work}/tree"), "destination": "tree-back", "delete": true, "dry_run": true}),
        )
        .await;
    assert_eq!(planned["state"], "done", "{planned}");

    // Paths only Linux has go through Linux itself (here, this computer's /bin/sh).
    let private = fixture.home.join("linux-private");
    std::fs::create_dir_all(&private).unwrap();
    std::fs::write(private.join("notes.txt"), "私人 private file").unwrap();
    let private = private.to_str().unwrap().to_owned();
    let uploaded = calls
        .call(
            "upload",
            json!({"server": SERVER, "source": format!("{private}/notes.txt"), "destination": work}),
        )
        .await;
    assert_eq!(uploaded["state"], "done", "{uploaded}");
    let downloaded = calls
        .call(
            "download",
            json!({"server": SERVER, "source": format!("{work}/notes.txt"), "destination": format!("{private}/back.txt")}),
        )
        .await;
    assert_eq!(downloaded["state"], "done", "{downloaded}");
    assert_eq!(
        std::fs::read_to_string(format!("{private}/back.txt")).unwrap(),
        "私人 private file"
    );
    let folder = calls
        .call(
            "upload",
            json!({"server": SERVER, "source": private, "destination": work}),
        )
        .await;
    assert_eq!(folder["state"], "failed", "{folder}");

    // Ending the MCP connection ends its jobs with their trees.
    let job = calls
        .call(
            "job_start",
            json!({"server": SERVER, "command": "\"ps:$PID\"; $p = Start-Process -PassThru -NoNewWindow ping -ArgumentList '-n','300','127.0.0.1'; \"child:$($p.Id)\"; ping -n 300 127.0.0.1 > $null"}),
        )
        .await;
    let id = job["job"].as_str().unwrap().to_owned();
    // PowerShell writes a line's text and its end apart; read until the child is named.
    let mut text = String::new();
    for _ in 0..10 {
        let more = calls
            .call(
                "job_read",
                json!({"job": id, "offset": text.len(), "wait_ms": 3000}),
            )
            .await;
        text.push_str(more["output"].as_str().unwrap());
        if text.contains("child:") && text.ends_with('\n') {
            break;
        }
    }
    let pids = [number_after(&text, "ps"), number_after(&text, "child")];
    let Calls { attach, .. } = calls;
    drop(attach);
    tokio::time::sleep(Duration::from_secs(4)).await;
    let check = cm_ssh::Connection::open(&route(&target), &cm_ssh::ConnectOptions::default())
        .await
        .unwrap()
        .0;
    assert_eq!(check.platform(), cm_ssh::Platform::Windows);
    let left = check
        .exec(cm_ssh::ExecRequest {
            command: cm_ssh::powershell::command(&format!(
                "@(Get-Process -Id {},{} -ErrorAction SilentlyContinue).Count\nRemove-Item -LiteralPath {} -Recurse -Force\n",
                pids[0],
                pids[1],
                cm_ssh::powershell::literal(&root)
            )),
            stdin: None,
            timeout: Duration::from_secs(30),
            max_output: 4096,
        })
        .await
        .unwrap();
    assert_eq!(
        String::from_utf8_lossy(&left.stdout).trim(),
        "0",
        "{left:?}"
    );
    connections.cancel();
    serving.abort();
}

/// Waits for a transfer the tool left running.
async fn finish(calls: &mut Calls, mut answer: Value) -> Value {
    while answer["state"] == "running" {
        answer = calls
            .call(
                "transfer_wait",
                json!({"transfer": answer["transfer"].clone(), "wait_ms": 50_000}),
            )
            .await;
    }
    assert_eq!(answer["state"], "done", "{answer}");
    answer
}

fn route(target: &Target) -> cm_ssh::Route {
    let key = std::fs::read_to_string(&target.key).unwrap();
    cm_ssh::Route {
        transport: cm_ssh::Transport::Direct,
        hops: vec![cm_ssh::Hop {
            host: target.host.clone(),
            port: target.port,
            user: target.user.clone(),
            credentials: cm_ssh::Credentials::Key(Arc::new(
                cm_ssh::decode_private_key(&key, None).unwrap(),
            )),
            host_key: cm_ssh::HostKeyCheck::Expect(
                cm_ssh::HostKey::parse_openssh(&target.host_key).unwrap(),
            ),
        }],
    }
}
