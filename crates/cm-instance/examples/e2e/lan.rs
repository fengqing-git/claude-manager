//! LAN access with a real VM: private addresses are blocked while it is off; once on,
//! TCP, UDP and ping reach this computer and a real LAN service directly, bulk transfers
//! run at full speed, and switching it off resets what is open.
//!
//! The servers listen on this Mac's own LAN address (`E2E_LAN_HOST`, else the address of
//! the default route). `E2E_LAN_SERVICE=host:port` names a real HTTP service on the LAN,
//! such as the router's page; it is fetched once with a plain GET.

use std::net::{Ipv4Addr, SocketAddrV4};
use std::time::Duration;

use anyhow::{Context, bail};
use cm_instance::InstanceRuntime;
use tokio::io::{AsyncBufReadExt, AsyncReadExt, AsyncWriteExt, BufReader};
use tokio::net::{TcpListener, TcpStream, UdpSocket};
use tokio::time::Instant;

use crate::env::Env;
use crate::guest;

const BYTES: u64 = 2 << 30;
const CHUNK: usize = 256 * 1024;

pub async fn lan(env: &mut Env, runtime: &InstanceRuntime) -> anyhow::Result<()> {
    let host = host_address()?;
    let listener = TcpListener::bind((host, 0)).await?;
    let tcp_port = listener.local_addr()?.port();
    tokio::spawn(async move {
        while let Ok((stream, _)) = listener.accept().await {
            tokio::spawn(serve(stream));
        }
    });
    let udp = UdpSocket::bind((host, 0)).await?;
    let udp_port = udp.local_addr()?.port();
    tokio::spawn(async move {
        let mut buf = vec![0; 2048];
        while let Ok((len, from)) = udp.recv_from(&mut buf).await {
            let _ = udp.send_to(&buf[..len], from).await;
        }
    });
    let report = &mut env.report;
    report.note(
        "LAN servers",
        format!("{host}, TCP {tcp_port}, UDP {udp_port}"),
    );

    runtime.set_lan_access(false);
    let blocked = guest::sh(runtime, &probe(host, tcp_port)).await?;
    report.check(
        "LAN off: this computer's LAN address is unreachable",
        !blocked.stdout.contains("connected"),
        blocked.stdout.trim(),
    );

    runtime.set_lan_access(true);
    let echoed = guest::sh(runtime, &echo(host, tcp_port)).await?;
    report.check(
        "LAN on: TCP echo with this computer",
        echoed.stdout.trim() == "echo ok",
        format!("{}{}", echoed.stdout.trim(), echoed.stderr.trim()),
    );
    let datagram = guest::sh(runtime, &udp_echo(host, udp_port)).await?;
    report.check(
        "LAN on: UDP echo with this computer",
        datagram.stdout.trim() == "udp ok",
        format!("{}{}", datagram.stdout.trim(), datagram.stderr.trim()),
    );
    let pinged = guest::sh(runtime, &ping(host)).await?;
    report.check(
        "LAN on: ping this computer",
        pinged.stdout.contains(" 0% packet loss"),
        last_lines(&pinged.stdout, 2),
    );
    if let Some(service) = std::env::var("E2E_LAN_SERVICE")
        .ok()
        .and_then(|value| value.parse::<SocketAddrV4>().ok())
    {
        let fetched = guest::sh(
            runtime,
            &format!("curl -sS -m 10 -o /dev/null -w 'http=%{{http_code}}' http://{service}/"),
        )
        .await?;
        let code = fetched.stdout.trim().trim_start_matches("http=");
        report.check(
            &format!("LAN on: HTTP from the real LAN service {service}"),
            code.len() == 3 && code != "000",
            format!("{}{}", fetched.stdout.trim(), fetched.stderr.trim()),
        );
        let pinged = guest::sh(runtime, &ping(*service.ip())).await?;
        report.check(
            &format!("LAN on: ping {}", service.ip()),
            pinged.stdout.contains(" 0% packet loss"),
            last_lines(&pinged.stdout, 2),
        );
    } else {
        report.note(
            "LAN service",
            "E2E_LAN_SERVICE not set: no third-party LAN service checked",
        );
    }
    let proxied: Vec<String> = env
        .socks
        .connects()
        .into_iter()
        .filter(|line| line.contains(&host.to_string()))
        .collect();
    env.report.check(
        "LAN traffic never reached the proxy",
        proxied.is_empty(),
        proxied.join("; "),
    );

    throughput(env, runtime, host, tcp_port).await?;

    let hold_script = hold(host, tcp_port);
    let (held, ()) = tokio::join!(guest::sh(runtime, &hold_script), async {
        tokio::time::sleep(Duration::from_secs(4)).await;
        runtime.set_lan_access(false);
    });
    let held = held?;
    env.report.check(
        "LAN off again: the open connection is reset",
        held.stdout.contains("ready") && held.stdout.contains("ConnectionResetError"),
        held.stdout.trim().replace('\n', " / "),
    );
    let again = guest::sh(runtime, &probe(host, tcp_port)).await?;
    env.report.check(
        "LAN off again: new connections are refused",
        !again.stdout.contains("connected"),
        again.stdout.trim(),
    );
    Ok(())
}

/// One line names the job: `echo`, `send <bytes>`, `recv` (answers the count) or `hold`.
async fn serve(stream: TcpStream) -> anyhow::Result<()> {
    stream.set_nodelay(true)?;
    let (read, mut write) = stream.into_split();
    let mut reader = BufReader::with_capacity(CHUNK, read);
    let mut line = String::new();
    reader.read_line(&mut line).await?;
    let mut words = line.split_whitespace();
    match (words.next(), words.next()) {
        (Some("echo"), _) => {
            tokio::io::copy(&mut reader, &mut write).await?;
        }
        (Some("send"), Some(bytes)) => {
            let mut left: u64 = bytes.parse()?;
            let chunk = vec![0; CHUNK];
            while left > 0 {
                let len = usize::try_from(left.min(CHUNK as u64))?;
                write.write_all(&chunk[..len]).await?;
                left -= len as u64;
            }
        }
        (Some("recv"), _) => {
            let mut buf = vec![0; CHUNK];
            let mut count = 0u64;
            loop {
                let len = reader.read(&mut buf).await?;
                if len == 0 {
                    break;
                }
                count += len as u64;
            }
            write.write_all(format!("{count}\n").as_bytes()).await?;
        }
        (Some("hold"), _) => {
            let mut buf = [0; 1];
            let _ = reader.read(&mut buf).await;
        }
        _ => bail!("unknown job {line:?}"),
    }
    Ok(())
}

async fn throughput(
    env: &mut Env,
    runtime: &InstanceRuntime,
    host: Ipv4Addr,
    port: u16,
) -> anyhow::Result<()> {
    let script = format!(
        r#"python3 - <<'EOF'
import socket, time
n = {BYTES}
s = socket.create_connection(("{host}", {port}))
s.sendall(b"send %d\n" % n)
buffer = bytearray(1 << 20)
got = 0
start = time.monotonic()
while True:
    r = s.recv_into(buffer)
    if not r:
        break
    got += r
down = time.monotonic() - start
s = socket.create_connection(("{host}", {port}))
s.sendall(b"recv\n")
chunk = bytes(1 << 20)
sent = 0
start = time.monotonic()
while sent < n:
    s.sendall(chunk)
    sent += len(chunk)
s.shutdown(socket.SHUT_WR)
counted = int(s.recv(64).decode().strip() or 0)
up = time.monotonic() - start
print(got, down, counted, up)
EOF"#
    );
    let cpu_before = own_cpu_seconds();
    let wall = Instant::now();
    let ran = guest::sh(runtime, &script).await?;
    let wall = wall.elapsed().as_secs_f64();
    let cpu = own_cpu_seconds() - cpu_before;
    let numbers: Vec<f64> = ran
        .stdout
        .split_whitespace()
        .filter_map(|word| word.parse().ok())
        .collect();
    let &[got, down, counted, up] = numbers.as_slice() else {
        env.report.check(
            "LAN throughput",
            false,
            format!("{} {}", ran.stdout, ran.stderr),
        );
        return Ok(());
    };
    let rate = |bytes: f64, seconds: f64| bytes / seconds / 1e6;
    let (down_rate, up_rate) = (rate(got, down), rate(counted, up));
    env.report.check(
        "LAN throughput: 2 GiB each way, intact",
        got as u64 == BYTES && counted as u64 == BYTES,
        format!(
            "down {down_rate:.0} MB/s ({:.0} Mbit/s), up {up_rate:.0} MB/s ({:.0} Mbit/s); test process CPU {:.0}% over {wall:.1}s",
            down_rate * 8.0,
            up_rate * 8.0,
            cpu / wall * 100.0,
        ),
    );
    Ok(())
}

fn probe(host: Ipv4Addr, port: u16) -> String {
    format!(
        r#"python3 - <<'EOF'
import socket
try:
    socket.create_connection(("{host}", {port}), timeout=5)
    print("connected")
except Exception as error:
    print(type(error).__name__, error)
EOF"#
    )
}

fn echo(host: Ipv4Addr, port: u16) -> String {
    format!(
        r#"python3 - <<'EOF'
import os, socket
payload = os.urandom(1 << 20)
s = socket.create_connection(("{host}", {port}), timeout=10)
s.sendall(b"echo\n" + payload)
s.shutdown(socket.SHUT_WR)
back = bytearray()
while True:
    data = s.recv(65536)
    if not data:
        break
    back += data
print("echo ok" if bytes(back) == payload else "echo mismatch %d" % len(back))
EOF"#
    )
}

fn udp_echo(host: Ipv4Addr, port: u16) -> String {
    format!(
        r#"python3 - <<'EOF'
import socket
s = socket.socket(socket.AF_INET, socket.SOCK_DGRAM)
s.settimeout(3)
ok = 0
for i in range(5):
    message = b"cm-lan-%d" % i
    s.sendto(message, ("{host}", {port}))
    if s.recvfrom(2048)[0] == message:
        ok += 1
print("udp ok" if ok == 5 else "udp %d of 5" % ok)
EOF"#
    )
}

fn ping(host: Ipv4Addr) -> String {
    format!("ping -c 3 -W 2 {host} 2>&1 || true")
}

fn hold(host: Ipv4Addr, port: u16) -> String {
    format!(
        r#"python3 - <<'EOF'
import socket
s = socket.create_connection(("{host}", {port}), timeout=10)
s.sendall(b"hold\n")
print("ready", flush=True)
s.settimeout(30)
try:
    print("eof" if not s.recv(1) else "data")
except Exception as error:
    print(type(error).__name__)
EOF"#
    )
}

/// This Mac's address on the LAN: the source address of the default route.
fn host_address() -> anyhow::Result<Ipv4Addr> {
    if let Ok(value) = std::env::var("E2E_LAN_HOST") {
        return value.parse().context("E2E_LAN_HOST is not an IPv4 address");
    }
    let socket = std::net::UdpSocket::bind("0.0.0.0:0")?;
    socket.connect("192.0.2.1:9")?;
    let std::net::SocketAddr::V4(local) = socket.local_addr()? else {
        bail!("no IPv4 default route");
    };
    let ip = *local.ip();
    if !ip.is_private() {
        bail!("{ip} is not a private address; set E2E_LAN_HOST");
    }
    Ok(ip)
}

fn last_lines(text: &str, count: usize) -> String {
    let lines: Vec<&str> = text.lines().collect();
    lines[lines.len().saturating_sub(count)..].join(" / ")
}

fn own_cpu_seconds() -> f64 {
    use nix::sys::resource::{UsageWho, getrusage};
    getrusage(UsageWho::RUSAGE_SELF)
        .map(|usage| {
            let (user, system) = (usage.user_time(), usage.system_time());
            user.tv_sec() as f64
                + user.tv_usec() as f64 / 1e6
                + system.tv_sec() as f64
                + system.tv_usec() as f64 / 1e6
        })
        .unwrap_or(0.0)
}
