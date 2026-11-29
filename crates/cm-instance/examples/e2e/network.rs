//! Exit IP, leak checks inside and outside the VM, fail-closed behaviour and throughput.

use std::time::{Duration, Instant};

use anyhow::Context;
use cm_instance::{InstanceRuntime, ProxyHealth};

use crate::env::{self, Env};
use crate::guest;

/// Milliseconds a guest command took, measured inside Linux.
const TIMED: &str = r#"timed() {
    start=$(date +%s%N)
    "$@" >/dev/null 2>/tmp/cm-e2e-err
    code=$?
    end=$(date +%s%N)
    echo "exit=$code ms=$(( (end - start) / 1000000 )) err=$(head -c 160 /tmp/cm-e2e-err | tr '\n' ' ')"
}
"#;

pub async fn exit_ip(env: &mut Env, runtime: &InstanceRuntime) -> anyhow::Result<()> {
    let host = runtime.check_exit_ip().await?;
    let ran = guest::sh(
        runtime,
        "curl -s -m 20 https://www.cloudflare.com/cdn-cgi/trace",
    )
    .await?;
    let inside = ran
        .stdout
        .lines()
        .find_map(|line| line.strip_prefix("ip="))
        .unwrap_or("")
        .to_owned();
    env.report.check(
        "exit IP (Mac check = inside Linux)",
        inside == host.ip.to_string(),
        format!(
            "host {} (country {:?}, {} ms, {:?}) / guest {inside}",
            host.ip,
            host.country,
            host.latency.as_millis(),
            host.source
        ),
    );
    Ok(())
}

pub async fn leaks(env: &mut Env, runtime: &InstanceRuntime) -> anyhow::Result<()> {
    // Test tools only; installing them also exercises apt through the proxy.
    let tools = guest::root(
        runtime,
        "DEBIAN_FRONTEND=noninteractive apt-get install -y --no-install-recommends bind9-dnsutils iputils-ping >/dev/null 2>&1; echo $?",
    )
    .await?;
    env.report.note(
        "test tools (dig, ping)",
        format!("apt exit {}", tools.stdout.trim()),
    );

    let ipv6 = guest::sh(
        runtime,
        "ip -6 -o addr show | awk '{print $2}' | sort -u | tr '\\n' ' '",
    )
    .await?;
    env.report.check(
        "ip -6 addr shows only lo",
        ipv6.stdout.trim() == "lo",
        ipv6.stdout.trim(),
    );

    let curl6 = guest::sh(
        runtime,
        &format!("{TIMED}timed curl -6 -sS -m 5 https://www.cloudflare.com/cdn-cgi/trace"),
    )
    .await?;
    env.report.check(
        "curl -6 fails",
        !curl6.stdout.contains("exit=0 "),
        curl6.stdout.trim(),
    );

    for address in ["192.168.1.1", "10.0.0.1", "169.254.169.254"] {
        let ran = guest::sh(
            runtime,
            &format!("{TIMED}timed curl -sS -m 5 http://{address}/"),
        )
        .await?;
        let line = ran.stdout.trim().to_owned();
        let ms = field(&line, "ms=").unwrap_or(u64::MAX);
        env.report.check(
            &format!("curl {address} fails at once"),
            !line.starts_with("exit=0 ") && ms < 1000,
            line,
        );
    }

    let udp = guest::sh(
        runtime,
        r#"python3 - <<'EOF'
import socket
s = socket.socket(socket.AF_INET, socket.SOCK_DGRAM)
s.settimeout(3)
s.connect(("8.8.8.8", 443))
s.send(b"x")
try:
    s.recv(16)
    print("answered")
except ConnectionRefusedError:
    print("refused")
except socket.timeout:
    print("timeout")
EOF"#,
    )
    .await?;
    env.report.check(
        "UDP 8.8.8.8:443 refused",
        udp.stdout.trim() == "refused",
        udp.stdout.trim(),
    );

    let before = env.socks.connects().len();
    let stats_before = runtime.net().stats().dns_queries;
    let dns = guest::sh(
        runtime,
        "getent hosts example.com | head -1; echo ---; dig +short +time=3 example.com | head -2; echo ---; dig +short +time=3 @9.9.9.9 example.com | head -2",
    )
    .await?;
    let parts: Vec<&str> = dns.stdout.split("---").map(str::trim).collect();
    let answered = parts.len() == 3 && parts.iter().all(|part| !part.is_empty());
    let asked_9999 = env.socks.connects()[before..]
        .iter()
        .any(|line| line.contains("9.9.9.9"));
    let queries = runtime.net().stats().dns_queries - stats_before;
    env.report.check(
        "DNS works and @9.9.9.9 is answered by the gateway",
        answered && !asked_9999,
        format!(
            "getent/dig/dig@9.9.9.9 answered: {answered}; proxy asked for 9.9.9.9: {asked_9999}; gateway saw {queries} queries"
        ),
    );

    let ping = guest::sh(
        runtime,
        "ping -c 2 -W 1 1.1.1.1 >/dev/null 2>&1; echo exit=$?",
    )
    .await?;
    env.report.check(
        "ping 1.1.1.1 fails",
        ping.stdout.trim() != "exit=0",
        ping.stdout.trim(),
    );
    host_side(env, runtime).await
}

async fn host_side(env: &mut Env, runtime: &InstanceRuntime) -> anyhow::Result<()> {
    let helper = env.helper_pid().context("no helper process")?;
    let helper_sockets = env::inet_sockets(helper);
    env.report.check(
        "helper has no inet sockets",
        helper_sockets.is_empty(),
        format!("pid {helper}: {helper_sockets:?}"),
    );
    let qemu = env.our_qemu_processes();
    let qemu_sockets: Vec<String> = qemu
        .iter()
        .flat_map(|pid| env::inet_sockets(*pid))
        .collect();
    env.report.check(
        "VZ XPC process has no inet sockets",
        !qemu.is_empty() && qemu_sockets.is_empty(),
        format!("pids {qemu:?}: {qemu_sockets:?}"),
    );

    // While Linux downloads, every inet socket of this process must lead to the proxy.
    let ran = guest::sh(
        runtime,
        r#"cat > /tmp/cm-e2e-download.py <<'EOF'
import socket, sys
s = socket.create_connection(("1.2.3.4", 5201))
s.sendall(b"send %d\n" % int(sys.argv[1]))
while s.recv(1 << 20):
    pass
EOF
nohup python3 /tmp/cm-e2e-download.py 40000000000 >/dev/null 2>&1 &
sleep 2
pgrep -f cm-e2e-download.py >/dev/null && echo running"#,
    )
    .await?;
    let ours = env::inet_sockets(std::process::id());
    let proxy = format!("->127.0.0.1:{}", env.socks.port);
    let is_only_proxy = !ours.is_empty() && ours.iter().all(|line| line.contains(&proxy));
    env.report.check(
        "test process talks only to the proxy during guest traffic",
        is_only_proxy && ran.stdout.trim() == "running",
        format!(
            "{} inet sockets, download {}; e.g. {:?}",
            ours.len(),
            ran.stdout.trim(),
            ours.first()
        ),
    );
    guest::sh(
        runtime,
        "pkill -f cm-e2e-download.py; rm -f /tmp/cm-e2e-download.py",
    )
    .await?;
    Ok(())
}

pub async fn fail_closed(env: &mut Env, runtime: &InstanceRuntime) -> anyhow::Result<()> {
    env.socks.stop().await?;
    let ran = guest::sh(
        runtime,
        &format!(
            "{TIMED}timed curl -sS -m 10 https://example.com/; timed curl -sS -m 10 https://1.1.1.1/; timed curl -sS -m 10 https://8.8.4.4/"
        ),
    )
    .await?;
    let lines: Vec<&str> = ran.stdout.lines().collect();
    let is_fast = lines.len() == 3
        && lines.iter().all(|line| {
            !line.starts_with("exit=0 ") && field(line, "ms=").is_some_and(|ms| ms < 1500)
        });
    env.report.check(
        "proxy down: new connections fail within ~1 s",
        is_fast,
        lines.join(" | "),
    );
    let mut health = runtime.net().health();
    let down = tokio::time::timeout(
        Duration::from_secs(30),
        health.wait_for(|health| *health == ProxyHealth::Down),
    )
    .await
    .is_ok();
    let alive = guest::sh(runtime, "echo alive").await?;
    env.report.check(
        "proxy down: health Down, VM keeps running",
        down && alive.stdout.trim() == "alive" && runtime.state().borrow().is_ready(),
        format!(
            "health {:?}, state {:?}",
            *runtime.net().health().borrow(),
            runtime.state().borrow().clone()
        ),
    );

    env.socks.restart().await?;
    let started = Instant::now();
    let healthy = tokio::time::timeout(
        Duration::from_secs(90),
        health.wait_for(|health| *health == ProxyHealth::Healthy),
    )
    .await
    .is_ok();
    let recovered_after = started.elapsed();
    let again = guest::sh(
        runtime,
        &format!("{TIMED}timed curl -sS -m 20 https://example.com/"),
    )
    .await?;
    env.report.check(
        "proxy back: the prober recovers",
        healthy && again.stdout.starts_with("exit=0 "),
        format!(
            "Healthy after {:.1}s; then {}",
            recovered_after.as_secs_f64(),
            again.stdout.trim()
        ),
    );
    Ok(())
}

pub async fn throughput(env: &mut Env, runtime: &InstanceRuntime) -> anyhow::Result<()> {
    const BYTES: u64 = 2 << 30;
    let script = format!(
        r#"python3 - <<'EOF'
import socket, time
n = {BYTES}
s = socket.create_connection(("1.2.3.4", 5201))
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
s = socket.create_connection(("1.2.3.4", 5201))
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
    let socks_pid = env.socks.pid().context("dev_socks is not running")?;
    let socks_cpu_before = env::cpu_seconds(socks_pid).unwrap_or(0.0);
    let cpu_before = own_cpu_seconds();
    let wall = Instant::now();
    let ran = guest::sh(runtime, &script).await?;
    let wall = wall.elapsed().as_secs_f64();
    let cpu = own_cpu_seconds() - cpu_before;
    let socks_cpu = env::cpu_seconds(socks_pid).unwrap_or(0.0) - socks_cpu_before;
    let numbers: Vec<f64> = ran
        .stdout
        .split_whitespace()
        .filter_map(|word| word.parse().ok())
        .collect();
    let &[got, down, counted, up] = numbers.as_slice() else {
        env.report.check(
            "throughput",
            false,
            format!("{} {}", ran.stdout, ran.stderr),
        );
        return Ok(());
    };
    let rate = |bytes: f64, seconds: f64| bytes / seconds / 1e6;
    let (down_rate, up_rate) = (rate(got, down), rate(counted, up));
    env.report.check(
        "throughput ≥ 300 Mbit/s (MTU 1500)",
        got as u64 == BYTES && counted as u64 == BYTES && down_rate.min(up_rate) * 8.0 >= 300.0,
        format!(
            "down {down_rate:.0} MB/s ({:.0} Mbit/s), up {up_rate:.0} MB/s ({:.0} Mbit/s); test process CPU {:.0}% over {wall:.1}s, dev_socks CPU {:.0}%",
            down_rate * 8.0,
            up_rate * 8.0,
            cpu / wall * 100.0,
            socks_cpu / wall * 100.0
        ),
    );
    Ok(())
}

fn own_cpu_seconds() -> f64 {
    use nix::sys::resource::{UsageWho, getrusage};
    getrusage(UsageWho::RUSAGE_SELF)
        .map(|usage| {
            let user = usage.user_time();
            let system = usage.system_time();
            user.tv_sec() as f64
                + user.tv_usec() as f64 / 1e6
                + system.tv_sec() as f64
                + system.tv_usec() as f64 / 1e6
        })
        .unwrap_or(0.0)
}

/// `key=<number>` inside a line.
fn field(line: &str, key: &str) -> Option<u64> {
    let start = line.find(key)? + key.len();
    line[start..]
        .split(|character: char| !character.is_ascii_digit())
        .next()?
        .parse()
        .ok()
}
