//! Terminal and exec sessions, and what `claude` does with `/login`.
//! Terminal output stays in memory; only verdicts and markers are reported.

use std::path::PathBuf;
use std::time::{Duration, Instant};

use bytes::Bytes;
use cm_instance::{ExitStatus, InstanceRuntime, SessionCommand, SessionEvent, SessionRequest};

use crate::env::Env;
use crate::guest::{self, Terminal};

pub async fn behaviour(env: &mut Env, runtime: &InstanceRuntime) -> anyhow::Result<()> {
    let root = PathBuf::from("/");
    let mut terminal = Terminal::open(
        runtime,
        SessionCommand::Exec(vec!["sh".into(), "-c".into(), "sleep 1; stty size".into()]),
        root.clone(),
        (80, 24),
    )
    .await?;
    terminal.resize(100, 30).await?;
    let status = terminal.wait_exit(Duration::from_secs(20)).await;
    let size = terminal.text().trim().to_owned();
    env.report.check(
        "PTY stty size follows a resize",
        size == "30 100" && status == Some(ExitStatus::Code(0)),
        format!("{size:?}, {status:?}"),
    );

    let mut terminal = Terminal::open(
        runtime,
        SessionCommand::Exec(vec!["sleep".into(), "100".into()]),
        root.clone(),
        (80, 24),
    )
    .await?;
    terminal.pump_for(Duration::from_millis(500)).await;
    let started = Instant::now();
    terminal.send(b"\x03").await?;
    let status = terminal.wait_exit(Duration::from_secs(10)).await;
    env.report.check(
        "Ctrl+C interrupts sleep 100",
        matches!(&status, Some(ExitStatus::Signal { name, .. }) if name == "INT"),
        format!("{status:?} after {} ms", started.elapsed().as_millis()),
    );

    let ran = guest::sh(runtime, "exit 42").await?;
    env.report.check(
        "sh -c 'exit 42' returns 42",
        ran.status == ExitStatus::Code(42),
        format!("{:?}", ran.status),
    );

    let ran = guest::sh(runtime, "echo out; echo err >&2").await?;
    env.report.check(
        "exec mode keeps stdout and stderr apart",
        ran.stdout == "out\n" && ran.stderr == "err\n",
        format!("stdout {:?} / stderr {:?}", ran.stdout, ran.stderr),
    );
    Ok(())
}

/// Pushes a large input through `cat` while taking its echo, so both directions of the SSH
/// connection are busy at once; the connection must keep moving and stay usable afterwards.
pub async fn bulk_echo(env: &mut Env, runtime: &InstanceRuntime) -> anyhow::Result<()> {
    const TOTAL: usize = 32 << 20;
    let mut session = runtime
        .open_session(SessionRequest {
            cwd: "/".into(),
            command: SessionCommand::Exec(vec!["cat".into()]),
            pty: None,
            env: Vec::new(),
            is_task: false,
        })
        .await?;
    let input = session.input().clone();
    let writing = tokio::spawn(async move {
        let chunk = Bytes::from(vec![0x5a; 64 << 10]);
        for _ in 0..TOTAL / chunk.len() {
            input.write(chunk.clone()).await?;
        }
        input.eof().await
    });
    let started = Instant::now();
    let echoed = tokio::time::timeout(Duration::from_secs(60), async {
        let mut echoed = 0;
        loop {
            match session.recv().await {
                Some(SessionEvent::Stdout(bytes)) => echoed += bytes.len(),
                Some(SessionEvent::Exit(_)) | None => return echoed,
                Some(_) => {}
            }
        }
    })
    .await;
    writing.abort();
    env.report.check(
        "32 MiB through cat with both directions busy",
        echoed == Ok(TOTAL),
        format!("{echoed:?} bytes in {} ms", started.elapsed().as_millis()),
    );
    let after = tokio::time::timeout(
        Duration::from_secs(10),
        guest::sh(runtime, "echo still here"),
    )
    .await;
    let is_answering = matches!(&after, Ok(Ok(ran)) if ran.stdout == "still here\n");
    env.report.check(
        "other sessions still answer afterwards",
        is_answering,
        if is_answering {
            "ok"
        } else {
            "no answer within 10 s"
        },
    );
    Ok(())
}

/// Leaves a session's output unread while it keeps producing: Linux must hold back that
/// session alone, other sessions must keep working, and nothing may be lost once it is read.
pub async fn unread_session(env: &mut Env, runtime: &InstanceRuntime) -> anyhow::Result<()> {
    const TOTAL: usize = 64 << 20;
    let mut session = runtime
        .open_session(SessionRequest {
            cwd: "/".into(),
            command: SessionCommand::Exec(vec![
                "sh".into(),
                "-c".into(),
                format!("head -c {TOTAL} /dev/zero"),
            ]),
            pty: None,
            env: Vec::new(),
            is_task: false,
        })
        .await?;
    tokio::time::sleep(Duration::from_secs(2)).await;
    let started = Instant::now();
    let other = tokio::time::timeout(
        Duration::from_secs(10),
        guest::sh(runtime, "echo still here"),
    )
    .await;
    let is_answering = matches!(&other, Ok(Ok(ran)) if ran.stdout == "still here\n");
    env.report.check(
        "another session answers while one is unread",
        is_answering,
        format!("{} ms", started.elapsed().as_millis()),
    );
    let started = Instant::now();
    let read = tokio::time::timeout(Duration::from_secs(60), async {
        let (mut bytes, mut is_intact) = (0, true);
        loop {
            match session.recv().await {
                Some(SessionEvent::Stdout(chunk)) => {
                    bytes += chunk.len();
                    is_intact &= chunk.iter().all(|&byte| byte == 0);
                }
                Some(SessionEvent::Exit(status)) => return (bytes, is_intact, Some(status)),
                None => return (bytes, is_intact, None),
                Some(_) => {}
            }
        }
    })
    .await;
    env.report.check(
        "the unread output arrives complete once read",
        matches!(read, Ok((TOTAL, true, Some(ExitStatus::Code(0))))),
        format!("{read:?} in {} ms", started.elapsed().as_millis()),
    );
    Ok(())
}

/// Runs `claude`, types `/login`, and records whether a login link arrives.
/// It never logs in: the session is closed right after.
pub async fn claude_login(env: &mut Env, runtime: &InstanceRuntime) -> anyhow::Result<()> {
    let home = PathBuf::from(&env.account.home);
    let mut terminal =
        Terminal::open(runtime, SessionCommand::Claude(Vec::new()), home, (120, 40)).await?;
    terminal.pump_for(Duration::from_secs(8)).await;
    let first_screen = markers(&terminal.text());
    terminal.send(b"/login").await?;
    terminal.pump_for(Duration::from_millis(500)).await;
    terminal.send(b"\r").await?;
    let mut url = terminal.wait_url(Duration::from_secs(20)).await;
    let mut steps = vec![format!("first screen {first_screen:?}")];
    // First run starts with onboarding (theme, then login method); Enter picks the defaults.
    for _ in 0..3 {
        if url.is_some() || terminal.status.is_some() {
            break;
        }
        terminal.send(b"\r").await?;
        url = terminal.wait_url(Duration::from_secs(10)).await;
        steps.push(format!("after Enter {:?}", markers(&terminal.text())));
    }
    // Opt-in debugging aid: the screen text (escape sequences removed) on stderr.
    if std::env::var_os("E2E_SHOW_SCREEN").is_some() {
        eprintln!(
            "--- claude screen ---\n{}\n---",
            printable(&terminal.text())
        );
    }
    let link = url.as_ref().map(|url| {
        format!(
            "{}://{}{}",
            url.scheme(),
            url.host_str().unwrap_or(""),
            url.path()
        )
    });
    // Leave without logging in.
    for key in [&b"\x1b"[..], b"\x03", b"\x03"] {
        let _ = terminal.send(key).await;
        terminal.pump_for(Duration::from_millis(300)).await;
    }
    env.report.check(
        "claude /login hands the login link to the Mac (OSC 7701)",
        link.is_some(),
        format!(
            "link {link:?}; {}; session ended: {:?}",
            steps.join("; "),
            terminal.status
        ),
    );
    Ok(())
}

/// Words that tell which screen Claude Code shows, without keeping its text.
fn markers(text: &str) -> Vec<&'static str> {
    let lower = text.to_lowercase();
    [
        "theme",
        "login",
        "log in",
        "sign in",
        "subscription",
        "console",
        "browser",
        "paste code",
        "welcome",
        "trust",
        "error",
    ]
    .into_iter()
    .filter(|marker| lower.contains(marker))
    .collect()
}

/// Terminal text without escape sequences, for reading by a person.
pub fn printable(text: &str) -> String {
    let mut out = String::new();
    let mut chars = text.chars().peekable();
    while let Some(character) = chars.next() {
        if character == '\x1b' {
            // Skip CSI/OSC sequences up to their final byte.
            if chars.peek() == Some(&'[') {
                chars.next();
                for next in chars.by_ref() {
                    if next.is_ascii_alphabetic() || next == '~' {
                        break;
                    }
                }
            } else if chars.peek() == Some(&']') {
                for next in chars.by_ref() {
                    if next == '\x07' {
                        break;
                    }
                }
            } else {
                chars.next();
            }
        } else if character == '\r' {
            out.push('\n');
        } else if !character.is_control() || character == '\n' {
            out.push(character);
        }
    }
    out.lines()
        .map(str::trim_end)
        .filter(|line| !line.is_empty())
        .collect::<Vec<_>>()
        .join("\n")
}
