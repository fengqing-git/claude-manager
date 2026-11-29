//! Development SOCKS5 server — FOR LOCAL TESTING ONLY.
//!
//! It binds 127.0.0.1 and dials destinations directly from the Mac, so it
//! hides nothing; it only stands in for a real proxy in end-to-end tests.
//! See `server.rs` for the protocol subset and the 1.2.3.4:5201 test service.
//!
//! ```text
//! cargo run -p cm-instance --example dev_socks -- --port 21080 [--user NAME] [--log FILE] [--dns-over-https [--doh-endpoint URL]]
//!     [--bandwidth BYTES_PER_SECOND] [--stall-once HOST [--stall-after BYTES]]
//! ```
//!
//! `--bandwidth` caps every connection's download rate; `--stall-once` freezes
//! the first connection to a host containing HOST after it delivered BYTES
//! (default 8 MiB), to test stall handling.
//!
//! With `--user`, the password is read from `DEV_SOCKS_PASSWORD` (so it does
//! not show up in `ps`). `--dns-over-https` answers DNS through Cloudflare's
//! DoH endpoint (or `--doh-endpoint`, e.g. `https://dns.google/dns-query`), for
//! networks that rewrite plain DNS (see `doh.rs`).
//! Prints `listening on 127.0.0.1:<port>` when ready.

mod doh;
mod server;

use std::io::Write;
use std::net::{Ipv4Addr, SocketAddr};
use std::path::PathBuf;

use anyhow::{Context, bail};

#[tokio::main]
async fn main() -> anyhow::Result<()> {
    let mut port = 0u16;
    let mut user = None;
    let mut log = None;
    let mut is_doh = false;
    let mut doh_endpoint = doh::DEFAULT_ENDPOINT.to_owned();
    let mut bandwidth = None;
    let mut stall_host = None;
    let mut stall_after = 8 << 20;
    let mut arguments = std::env::args().skip(1);
    while let Some(argument) = arguments.next() {
        let mut value = || arguments.next().context("missing value");
        match argument.as_str() {
            "--port" => port = value()?.parse().context("invalid port")?,
            "--user" => user = Some(value()?),
            "--log" => log = Some(PathBuf::from(value()?)),
            "--dns-over-https" => is_doh = true,
            "--doh-endpoint" => doh_endpoint = value()?,
            "--bandwidth" => bandwidth = Some(value()?.parse().context("invalid bandwidth")?),
            "--stall-once" => stall_host = Some(value()?),
            "--stall-after" => stall_after = value()?.parse().context("invalid byte count")?,
            other => bail!("unknown argument {other:?}"),
        }
    }
    let dns_over_https = if is_doh {
        Some(doh::Bridge::new(&doh_endpoint)?)
    } else {
        None
    };
    let credentials = match user {
        Some(user) => {
            let password = std::env::var("DEV_SOCKS_PASSWORD")
                .context("--user needs DEV_SOCKS_PASSWORD in the environment")?;
            Some((user, password))
        }
        None => None,
    };
    let listener =
        tokio::net::TcpListener::bind(SocketAddr::from((Ipv4Addr::LOCALHOST, port))).await?;
    println!("listening on {}", listener.local_addr()?);
    std::io::stdout().flush()?;
    let config = server::Config {
        credentials,
        log,
        dns_over_https,
        bandwidth,
        stall_once: stall_host.map(|host| server::StallOnce {
            host,
            after: stall_after,
            is_used: std::sync::atomic::AtomicBool::new(false),
        }),
    };
    server::serve(listener, config).await?;
    Ok(())
}
