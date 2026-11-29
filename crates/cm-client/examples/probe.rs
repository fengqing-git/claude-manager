//! A small client for manual checks against a running daemon (same `CM_HOME`/`CM_PROFILE`).
//!
//! ```text
//! cargo run -p cm-client --example probe -- events            # every event, one JSON per line
//! cargo run -p cm-client --example probe -- events --as-app   # the same, listening as an app window
//! ```
//!
//! It never starts a daemon. With `--as-app`, the daemon counts it as an open app window, so a
//! sign-in request does not make the daemon open the app.

use cm_client::{Client, ConnectOptions};
use cm_proto::ClientKind;

#[tokio::main(flavor = "current_thread")]
async fn main() -> Result<(), Box<dyn std::error::Error>> {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let kind = if args.iter().any(|arg| arg == "--as-app") {
        ClientKind::Gui
    } else {
        ClientKind::Cli
    };
    let options = ConnectOptions {
        daemon_program: None,
        ..ConnectOptions::from_env(kind)?
    };
    let client = Client::connect(&options).await?;
    match args
        .iter()
        .map(String::as_str)
        .collect::<Vec<_>>()
        .as_slice()
    {
        ["events"] | ["events", "--as-app"] => {
            let mut events = client.subscribe(None).await?;
            while let Some(event) = events.next_event().await {
                println!("{}", serde_json::to_string(&event)?);
            }
        }
        _ => {
            eprintln!("usage: probe events [--as-app]");
            std::process::exit(2);
        }
    }
    Ok(())
}
