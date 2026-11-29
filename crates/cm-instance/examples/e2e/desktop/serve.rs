//! `e2e desktop-serve`: the session's raw wire stream on `$CM_HOME/desktop/serve.sock`, for the
//! app's shell to connect to with `CM_DESKTOP_DEV_SOCKET`. Each connection is one session (this
//! step writes the keyring line); one at a time. Runs until Ctrl-C or stdin ends.

use std::os::unix::fs::PermissionsExt;

use cm_instance::{InstanceRuntime, SessionCommand, SessionEvent, SessionRequest};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::{UnixListener, UnixStream};

use crate::desktop::host::SESSION;
use crate::desktop::prepare;
use crate::env::Env;

pub async fn serve(env: &mut Env, runtime: &InstanceRuntime) -> anyhow::Result<()> {
    let version = prepare::install(env, runtime).await?;
    let secret = prepare::keyring_secret(env)?;
    let buttons = std::env::var("E2E_DESKTOP_BUTTONS").unwrap_or_else(|_| "hidden".into());
    let path = env.path("desktop/serve.sock");
    let _ = std::fs::remove_file(&path);
    let listener = UnixListener::bind(&path)?;
    std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o600))?;
    env.report.note(
        "desktop-serve",
        format!(
            "Claude Desktop {version}; listening on {} (buttons {buttons}); Ctrl-C or end stdin to stop",
            path.display()
        ),
    );
    // Stdin from /dev/null (a background run) never ends the step; a terminal or pipe does.
    let is_watching_stdin = std::io::IsTerminal::is_terminal(&std::io::stdin())
        || nix::sys::stat::fstat(std::io::stdin()).is_ok_and(|stat| {
            nix::sys::stat::SFlag::from_bits_truncate(stat.st_mode)
                .contains(nix::sys::stat::SFlag::S_IFIFO)
        });
    let mut stdin_closed = tokio::spawn(async move {
        if !is_watching_stdin {
            std::future::pending::<()>().await;
        }
        let mut stdin = tokio::io::stdin();
        let mut buffer = [0u8; 256];
        while matches!(stdin.read(&mut buffer).await, Ok(count) if count > 0) {}
    });
    loop {
        tokio::select! {
            _ = tokio::signal::ctrl_c() => break,
            _ = &mut stdin_closed => break,
            accepted = listener.accept() => {
                let (stream, _) = accepted?;
                eprintln!("desktop-serve: a client connected; opening a session");
                tokio::select! {
                    result = bridge(runtime, stream, &secret, &buttons, env) => {
                        if let Err(error) = result {
                            eprintln!("desktop-serve: session ended: {error:#}");
                        }
                    }
                    _ = tokio::signal::ctrl_c() => break,
                }
                eprintln!("desktop-serve: session closed; waiting for the next client");
            }
        }
    }
    let _ = std::fs::remove_file(&path);
    Ok(())
}

/// Copies bytes both ways until either side ends; stderr goes to a file.
async fn bridge(
    runtime: &InstanceRuntime,
    stream: UnixStream,
    secret: &str,
    buttons: &str,
    env: &Env,
) -> anyhow::Result<()> {
    let mut session = runtime
        .open_session(SessionRequest {
            cwd: "/".into(),
            command: SessionCommand::Exec(vec![
                SESSION.to_owned(),
                "--buttons".to_owned(),
                buttons.to_owned(),
            ]),
            pty: None,
            env: Vec::new(),
            is_task: false,
        })
        .await?;
    let input = session.input().clone();
    input.write(format!("{secret}\n").into_bytes()).await?;
    let (mut reader, mut writer) = stream.into_split();
    let to_guest = tokio::spawn(async move {
        let mut buffer = vec![0u8; 64 << 10];
        loop {
            match reader.read(&mut buffer).await {
                Ok(0) | Err(_) => break,
                Ok(count) => {
                    if input.write(buffer[..count].to_vec()).await.is_err() {
                        break;
                    }
                }
            }
        }
        let _ = input.eof().await;
    });
    let mut stderr = std::fs::File::create(env.path("desktop/serve-stderr.txt"))?;
    let mut is_client_gone = false;
    while let Some(event) = session.recv().await {
        match event {
            SessionEvent::Stdout(bytes) => {
                if !is_client_gone && writer.write_all(&bytes).await.is_err() {
                    is_client_gone = true;
                }
            }
            SessionEvent::Stderr(bytes) => {
                use std::io::Write;
                let _ = stderr.write_all(&bytes);
            }
            SessionEvent::Exit(status) => {
                eprintln!("desktop-serve: the display program exited: {status:?}");
                break;
            }
            _ => {}
        }
    }
    to_guest.abort();
    let _ = writer.shutdown().await;
    Ok(())
}
