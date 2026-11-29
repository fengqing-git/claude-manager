//! Where a burst's round trip waits: Linux's clock is matched to this Mac's with small echoes,
//! then each round is split into the way there, Linux's own time, and the way back.

use std::time::Instant;

use anyhow::bail;
use cm_instance::{InstanceRuntime, SessionEvent, SessionHandle};

use crate::desktop::perf_stats::Summary;

const RESPONDER: &str = r#"import sys, time
inp, out = sys.stdin.buffer, sys.stdout.buffer
size, mode = int(sys.argv[1]), sys.argv[2]
data, rounds = b'x' * size, []
while True:
    request = inp.read(1)
    if not request:
        break
    if request == b't':
        out.write(str(time.monotonic_ns()).encode().rjust(23) + b'\n')
        out.flush()
        continue
    got = time.monotonic_ns()
    if mode == 'up':
        left = size - 1
        while left:
            left -= len(inp.read1(left))
        got = time.monotonic_ns()
        out.write(b'!')
    else:
        out.write(data)
    out.flush()
    rounds.append((got, time.monotonic_ns()))
sys.stderr.write('\n'.join(f'{a} {b}' for a, b in rounds) + '\n')
"#;

pub struct Split {
    pub there: Summary,
    pub linux: Summary,
    pub back: Summary,
    pub total: Summary,
}

impl std::fmt::Display for Split {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(
            f,
            "total {} = there {} + Linux {} + back {}",
            self.total, self.there, self.linux, self.back
        )
    }
}

async fn read_line(session: &mut SessionHandle, pending: &mut Vec<u8>) -> anyhow::Result<String> {
    loop {
        if let Some(end) = pending.iter().position(|byte| *byte == b'\n') {
            let line: Vec<u8> = pending.drain(..=end).collect();
            return Ok(String::from_utf8_lossy(&line).trim().to_owned());
        }
        match session.recv().await {
            Some(SessionEvent::Stdout(bytes)) => pending.extend_from_slice(&bytes),
            Some(_) => {}
            None => bail!("the responder ended"),
        }
    }
}

/// `down`: one byte there, `size` back. `up`: `size` there, one byte back.
pub async fn split(
    runtime: &InstanceRuntime,
    size: usize,
    up: bool,
    open: impl AsyncFnOnce(&InstanceRuntime, &[&str]) -> anyhow::Result<SessionHandle>,
) -> anyhow::Result<Split> {
    let size_text = size.to_string();
    let mode = if up { "up" } else { "down" };
    let mut session = open(
        runtime,
        &["python3", "-u", "-c", RESPONDER, &size_text, mode],
    )
    .await?;
    let base = Instant::now();
    let host_ns = || base.elapsed().as_nanos() as i128;
    let mut pending = Vec::new();
    // Linux's monotonic clock minus this side's, from the tightest echo.
    let mut best: Option<(i128, i128)> = None;
    for _ in 0..30 {
        let sent = host_ns();
        session.input().write(b"t".to_vec()).await?;
        let line = read_line(&mut session, &mut pending).await?;
        let received = host_ns();
        let guest: i128 = line.parse()?;
        let trip = received - sent;
        let offset = guest - (sent + received) / 2;
        if best.is_none_or(|(tightest, _)| trip < tightest) {
            best = Some((trip, offset));
        }
    }
    let offset = best.map_or(0, |(_, offset)| offset);
    let burst = vec![0x5au8; size];
    let mut host = Vec::new();
    for _ in 0..40 {
        let sent = host_ns();
        if up {
            for chunk in burst.chunks(32 << 10) {
                session.input().write(chunk.to_vec()).await?;
            }
        } else {
            session.input().write(b"?".to_vec()).await?;
        }
        let want = if up { 1 } else { size };
        let mut got = 0;
        while got < want {
            match session.recv().await {
                Some(SessionEvent::Stdout(bytes)) => got += bytes.len(),
                Some(_) => {}
                None => bail!("the responder ended"),
            }
        }
        host.push((sent, host_ns()));
    }
    session.input().eof().await?;
    let mut stderr = Vec::new();
    loop {
        match session.recv().await {
            Some(SessionEvent::Stderr(bytes)) => stderr.extend_from_slice(&bytes),
            Some(SessionEvent::Exit(_)) | None => break,
            Some(_) => {}
        }
    }
    let guest: Vec<(i128, i128)> = String::from_utf8_lossy(&stderr)
        .lines()
        .filter_map(|line| {
            let (got, done) = line.split_once(' ')?;
            Some((got.parse().ok()?, done.parse().ok()?))
        })
        .collect();
    let ms = |ns: i128| ns as f64 / 1e6;
    let rounds: Vec<_> = host.iter().zip(&guest).skip(5).collect();
    Ok(Split {
        there: Summary::of(
            rounds
                .iter()
                .map(|((sent, _), (got, _))| ms(got - offset - sent))
                .collect(),
        ),
        linux: Summary::of(
            rounds
                .iter()
                .map(|(_, (got, done))| ms(done - got))
                .collect(),
        ),
        back: Summary::of(
            rounds
                .iter()
                .map(|((_, back), (_, done))| ms(back - (done - offset)))
                .collect(),
        ),
        total: Summary::of(
            rounds
                .iter()
                .map(|((sent, back), _)| ms(back - sent))
                .collect(),
        ),
    })
}
