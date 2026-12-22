//! `e2e desktop-perf`: where a 桌面版 frame's time goes. Runs Claude Desktop and, beside it, a
//! long stand-in conversation drawn by Claude Desktop's own Electron (`perf_app/`), then times
//! idle, scrolling, a streaming reply, typing and resizing at each scale. The display program
//! logs its side (`DESKTOP_DISPLAY_TIMING`); this side logs arrivals and answers frames at
//! once, so the round trip leaves out drawing on this Mac (the app's page adds that).
//!
//! `E2E_PERF_SCALES` (default `2,1`; a whole scale as a Mac sends it, one with a decimal
//! point, such as `1.25`, exact as Windows sends it), `E2E_PERF_REFRESH_MHZ` (the refresh rate told to Linux
//! apps; 60000 by default), `E2E_PERF_IN_FLIGHT` (frames a window may have unanswered, 1 or
//! 2; the most by default), `E2E_PERF_PAGE_MS` (answer each frame as if a page took this
//! long to draw it, one after another; 0, answering on arrival, by default),
//! `E2E_PERF_ACK_DELAY_MS` (each answer that much later still, frames overlapping, like a long
//! way back). Transport only: `E2E_PERF_ONLY=transport`, with `E2E_PERF_BURSTS`
//! (KiB, comma-separated), `E2E_PERF_SPLIT` (each round split by matched clocks) and
//! `E2E_PERF_SPIN=n` (n busy vCPUs). Results: the report, and `$CM_HOME/desktop/perf/`.

use std::time::{Duration, Instant};

use anyhow::{Context, bail};
use cm_desktop_wire::{
    MAX_SCALE, SCALE_DENOMINATOR, ToGuest, ToHost, VERSION, WindowId, whole_scale,
};
use cm_instance::{InstanceRuntime, SessionCommand, SessionHandle, SessionRequest};

use crate::desktop::checks::SCREEN;
use crate::desktop::host::Host;
use crate::desktop::perf_stats::{self, Phase};
use crate::desktop::{input, prepare};
use crate::env::{Env, cpu_seconds};
use crate::guest;

const APP_FILES: [(&str, &str); 3] = [
    ("package.json", include_str!("perf_app/package.json")),
    ("main.js", include_str!("perf_app/main.js")),
    ("page.html", include_str!("perf_app/page.html")),
];
const APP_DIR: &str = "$HOME/.cache/cm-perf-app";
/// Frames of each phase kept whole for replaying through the page's decoder.
const CAPTURED_PER_PHASE: usize = 12;
const KEY_F6: u32 = 64;
const KEY_F7: u32 = 65;
const KEY_F8: u32 = 66;
const KEY_F9: u32 = 67;
const TYPED: &[u32] = &[
    20, 35, 18, 57, 19, 18, 31, 22, 25, 49, 31, 18, 57, 16, 22, 32, 18, 31, 57, 23, 49, 57, 34, 24,
    24, 32, 57, 35, 18, 38, 38, 24, 57, 17, 24, 19, 38, 32,
];

pub async fn perf(env: &mut Env, runtime: &InstanceRuntime) -> anyhow::Result<()> {
    let scales = perf_scales(&std::env::var("E2E_PERF_SCALES").unwrap_or_else(|_| "2,1".into()))?;
    let version = prepare::install(env, runtime).await?;
    let secret = prepare::keyring_secret(env)?;
    stage_app(env, runtime).await?;
    let out = env.path("desktop/perf");
    std::fs::create_dir_all(&out)?;
    let refresh = std::env::var("E2E_PERF_REFRESH_MHZ").ok();
    env.report.note(
        "desktop-perf",
        format!(
            "Claude Desktop {version}; scales {:?}; refresh told to Linux {} mHz; {} frames in flight; a stand-in page drawing each frame for {:?}, answering {:?} later",
            scales.iter().map(|scale| scale.label.as_str()).collect::<Vec<_>>(),
            refresh.as_deref().unwrap_or("60000 (default)"),
            perf_in_flight(),
            page_time(),
            env_ms("E2E_PERF_ACK_DELAY_MS")
        ),
    );
    transport(env, runtime).await?;
    if std::env::var("E2E_PERF_ONLY").is_ok_and(|only| only == "transport") {
        return Ok(());
    }
    for scale in &scales {
        run_scale(env, runtime, &secret, scale, refresh.as_deref()).await?;
    }
    Ok(())
}

/// `E2E_PERF_SCALES`, every entry a scale: one that is not stops the run before it starts.
fn perf_scales(list: &str) -> anyhow::Result<Vec<PerfScale>> {
    list.split(',')
        .map(|entry| {
            PerfScale::parse(entry).with_context(|| {
                format!(
                    "E2E_PERF_SCALES: {entry:?} is not a scale from 1 to {MAX_SCALE}, whole (2) or with a decimal point (1.25), in a list split by commas"
                )
            })
        })
        .collect()
}

/// A scale as this computer's hello gives it.
#[derive(Debug, Clone)]
pub struct PerfScale {
    /// `2`, `1.25`.
    pub label: String,
    pub scale: u32,
    pub scale_120: Option<u32>,
}

impl PerfScale {
    /// `2` is whole, as a Mac sends it; `1.25` (any decimal point) exact, as Windows does.
    pub fn parse(text: &str) -> Option<Self> {
        let text = text.trim();
        if let Ok(scale) = text.parse::<u32>() {
            return (1..=MAX_SCALE).contains(&scale).then(|| Self {
                label: text.to_owned(),
                scale,
                scale_120: None,
            });
        }
        let exact: f64 = text.parse().ok()?;
        let scale_120 = (exact * f64::from(SCALE_DENOMINATOR)).round();
        if !(f64::from(SCALE_DENOMINATOR)..=f64::from(MAX_SCALE * SCALE_DENOMINATOR))
            .contains(&scale_120)
        {
            return None;
        }
        let scale_120 = scale_120 as u32;
        Some(Self {
            label: text.to_owned(),
            scale: whole_scale(scale_120),
            scale_120: Some(scale_120),
        })
    }

    pub fn exact_120(&self) -> u32 {
        self.scale_120.unwrap_or(self.scale * SCALE_DENOMINATOR)
    }

    /// Buffer pixels for `logical` pixels: the frame's side.
    pub fn pixels(&self, logical: u32) -> u32 {
        (logical * self.exact_120()).div_ceil(SCALE_DENOMINATOR)
    }

    pub fn hello(&self, output: (u32, u32)) -> ToGuest {
        ToGuest::Hello {
            version: VERSION,
            scale: self.scale,
            output_width: output.0,
            output_height: output.1,
            dark: false,
            frames_in_flight: perf_in_flight(),
            scale_120: self.scale_120,
            work_area: None,
            sound: false,
        }
    }
}

/// Whether a window's last frame is its logical size at `scale`; a line saying what it was.
pub fn frame_fits(host: &Host, id: WindowId, scale: &PerfScale) -> (bool, String) {
    let Some(window) = host.windows.get(&id) else {
        return (false, format!("window {id} is gone"));
    };
    let (_, _, width, height) = window.rect;
    let expected = (scale.pixels(width), scale.pixels(height));
    let sent = (
        window.scale,
        window.scale_120,
        (window.width, window.height),
    );
    (
        (window.width, window.height) == expected
            && window.scale == scale.scale
            && window.scale_120 == scale.scale_120,
        format!(
            "{width}×{height} logical at {}: frame {}×{} (expected {}×{}), scale {} scale_120 {:?}",
            scale.label, sent.2.0, sent.2.1, expected.0, expected.1, sent.0, sent.1
        ),
    )
}

/// Copies Claude Desktop's Electron next to an `app.asar` of the stand-in conversation (the
/// package only loads apps from an asar).
pub(super) async fn stage_app(env: &mut Env, runtime: &InstanceRuntime) -> anyhow::Result<()> {
    let source = env.path("desktop/files/perf-app");
    std::fs::create_dir_all(&source)?;
    for (name, text) in APP_FILES {
        std::fs::write(source.join(name), text)?;
    }
    let source = source.canonicalize()?;
    let script = format!(
        r#"set -e
app={APP_DIR}
rm -rf "$app"; mkdir -p "$app/resources"
cp /usr/lib/claude-desktop/claude-desktop "$app/cm-perf"
for f in /usr/lib/claude-desktop/*; do n=$(basename "$f"); [ "$n" = claude-desktop ] || [ "$n" = resources ] || ln -s "$f" "$app/$n"; done
python3 - {source} "$app/resources/app.asar" <<'PY'
import json, os, struct, sys
src, out = sys.argv[1], sys.argv[2]
files, blobs, offset = {{}}, [], 0
for name in ['package.json', 'main.js', 'page.html']:
    data = open(os.path.join(src, name), 'rb').read()
    files[name] = {{'size': len(data), 'offset': str(offset)}}
    blobs.append(data)
    offset += len(data)
header = json.dumps({{'files': files}}).encode()
pad = (4 - len(header) % 4) % 4
pickle = struct.pack('<II', len(header) + 4 + pad, len(header)) + header + b'\0' * pad
with open(out, 'wb') as f:
    f.write(struct.pack('<II', 4, len(pickle)))
    f.write(pickle)
    for blob in blobs:
        f.write(blob)
PY
ls -la "$app/resources""#,
        source = cm_guest::quote(source.to_str().unwrap_or_default()),
    );
    let ran = guest::sh(runtime, &script).await?;
    if ran.status != cm_instance::ExitStatus::Code(0) {
        bail!("staging the perf app failed: {}{}", ran.stdout, ran.stderr);
    }
    Ok(())
}

async fn exec_session(runtime: &InstanceRuntime, argv: &[&str]) -> anyhow::Result<SessionHandle> {
    Ok(runtime
        .open_session(SessionRequest {
            cwd: "/".into(),
            command: SessionCommand::Exec(argv.iter().map(|word| (*word).to_owned()).collect()),
            pty: None,
            env: Vec::new(),
            is_task: false,
        })
        .await?)
}

/// The exec channel alone: small messages back and forth, and bulk both ways.
async fn transport(env: &mut Env, runtime: &InstanceRuntime) -> anyhow::Result<()> {
    let mut echo = exec_session(runtime, &["cat"]).await?;
    let mut trips = Vec::new();
    for round in 0..200u32 {
        let message = format!("{round:063}\n");
        let started = Instant::now();
        echo.input().write(message.clone().into_bytes()).await?;
        let mut got = 0;
        while got < message.len() {
            match echo.recv().await {
                Some(cm_instance::SessionEvent::Stdout(bytes)) => got += bytes.len(),
                Some(_) => {}
                None => bail!("the echo ended"),
            }
        }
        trips.push(started.elapsed().as_secs_f64() * 1000.0);
    }
    echo.input().eof().await?;
    let trips = perf_stats::Summary::of(trips);
    let mut sized = Vec::new();
    let sizes: Vec<usize> = std::env::var("E2E_PERF_BURSTS")
        .unwrap_or_else(|_| "4,64,150,400,1024".into())
        .split(',')
        .filter_map(|kib| kib.trim().parse::<usize>().ok())
        .map(|kib| kib << 10)
        .collect();
    for size in sizes {
        sized.push(format!(
            "{} KiB {} (Mac→Linux burst, one byte back: {})",
            size >> 10,
            request_reply(runtime, size).await?,
            burst_up(runtime, size).await?
        ));
    }
    // E2E_PERF_SPIN=n keeps n of Linux's vCPUs busy, so they never idle while measuring.
    let spin: usize = std::env::var("E2E_PERF_SPIN")
        .ok()
        .and_then(|count| count.parse().ok())
        .unwrap_or(0);
    if spin > 0 {
        guest::sh(
            runtime,
            &format!("for i in $(seq {spin}); do setsid -f sh -c 'while :; do :; done' </dev/null >/dev/null 2>&1; done"),
        )
        .await?;
    }
    if std::env::var_os("E2E_PERF_SPLIT").is_some() {
        for size in [32usize << 10, 128 << 10, 400 << 10] {
            for up in [false, true] {
                let split = crate::desktop::perf_transport::split(
                    runtime,
                    size,
                    up,
                    async |runtime, argv| exec_session(runtime, argv).await,
                )
                .await?;
                sized.push(format!(
                    "{} KiB {}: {split}",
                    size >> 10,
                    if up { "Mac→Linux" } else { "Linux→Mac" }
                ));
            }
        }
    }
    if spin > 0 {
        guest::sh(runtime, "pkill -f 'while :; do :; done' || true").await?;
    }

    let bulk: usize = 256 << 20;
    let mut down = exec_session(
        runtime,
        &["sh", "-c", &format!("head -c {bulk} /dev/urandom")],
    )
    .await?;
    let started = Instant::now();
    let mut received = 0usize;
    loop {
        match down.recv().await {
            Some(cm_instance::SessionEvent::Stdout(bytes)) => received += bytes.len(),
            Some(cm_instance::SessionEvent::Exit(_)) | None => break,
            Some(_) => {}
        }
    }
    let down_rate = received as f64 / started.elapsed().as_secs_f64() / 1e6;

    let up_bytes: usize = 64 << 20;
    let mut up = exec_session(runtime, &["sh", "-c", "wc -c"]).await?;
    let chunk = vec![0x5au8; 256 << 10];
    let started = Instant::now();
    for _ in 0..up_bytes / chunk.len() {
        up.input().write(chunk.clone()).await?;
    }
    up.input().eof().await?;
    let mut counted = String::new();
    loop {
        match up.recv().await {
            Some(cm_instance::SessionEvent::Stdout(bytes)) => {
                counted.push_str(&String::from_utf8_lossy(&bytes));
            }
            Some(cm_instance::SessionEvent::Exit(_)) | None => break,
            Some(_) => {}
        }
    }
    let up_rate = up_bytes as f64 / started.elapsed().as_secs_f64() / 1e6;
    env.report.note(
        "desktop-perf: exec channel (guest SSH over the VM's serial mux, no daemon)",
        format!(
            "64-byte echo round trip {trips}; one byte asked, a burst answered (ms) {}; Linux→Mac {down_rate:.0} MB/s ({received} bytes of random data); Mac→Linux {up_rate:.0} MB/s (Linux counted {})",
            sized.join(", "),
            counted.trim()
        ),
    );
    Ok(())
}

/// Round trips of `size` bytes to Linux and one byte back.
async fn burst_up(runtime: &InstanceRuntime, size: usize) -> anyhow::Result<perf_stats::Summary> {
    let script = format!(
        "import sys\nwhile True:\n    got = 0\n    while got < {size}:\n        chunk = sys.stdin.buffer.read1({size} - got)\n        if not chunk:\n            sys.exit()\n        got += len(chunk)\n    sys.stdout.buffer.write(b'!')\n    sys.stdout.buffer.flush()\n"
    );
    let mut session = exec_session(runtime, &["python3", "-u", "-c", &script]).await?;
    let burst = vec![0x5au8; size];
    let mut trips = Vec::new();
    for _ in 0..40 {
        let started = Instant::now();
        for chunk in burst.chunks(32 << 10) {
            session.input().write(chunk.to_vec()).await?;
        }
        loop {
            match session.recv().await {
                Some(cm_instance::SessionEvent::Stdout(_)) => break,
                Some(_) => {}
                None => bail!("the reader ended"),
            }
        }
        trips.push(started.elapsed().as_secs_f64() * 1000.0);
    }
    session.input().eof().await?;
    Ok(perf_stats::Summary::of(trips.split_off(5)))
}

/// Round trips of one byte to Linux and `size` bytes back, as a frame answer and the next
/// frame make.
async fn request_reply(
    runtime: &InstanceRuntime,
    size: usize,
) -> anyhow::Result<perf_stats::Summary> {
    let script = format!(
        "import sys\nout = sys.stdout.buffer\ndata = b'x' * {size}\nwhile sys.stdin.buffer.read(1):\n    out.write(data)\n    out.flush()\n"
    );
    let mut session = exec_session(runtime, &["python3", "-u", "-c", &script]).await?;
    let mut trips = Vec::new();
    for _ in 0..40 {
        let started = Instant::now();
        session.input().write(b"?".to_vec()).await?;
        let mut got = 0;
        while got < size {
            match session.recv().await {
                Some(cm_instance::SessionEvent::Stdout(bytes)) => got += bytes.len(),
                Some(_) => {}
                None => bail!("the responder ended"),
            }
        }
        trips.push(started.elapsed().as_secs_f64() * 1000.0);
    }
    session.input().eof().await?;
    Ok(perf_stats::Summary::of(trips.split_off(5)))
}

async fn run_scale(
    env: &mut Env,
    runtime: &InstanceRuntime,
    secret: &str,
    perf_scale: &PerfScale,
    refresh: Option<&str>,
) -> anyhow::Result<()> {
    let scale = perf_scale.label.as_str();
    let log = format!("/tmp/cm-perf-timing-{scale}.log");
    let mut display_env = vec![("DESKTOP_DISPLAY_TIMING".to_owned(), log.clone())];
    if let Some(refresh) = refresh {
        display_env.push(("DESKTOP_DISPLAY_REFRESH_MHZ".to_owned(), refresh.to_owned()));
    }
    let mut host = Host::open_with(runtime, "hidden", secret, &[], display_env).await?;
    host.ack_first = true;
    host.page_time = page_time();
    host.ack_delay = env_ms("E2E_PERF_ACK_DELAY_MS");
    host.send(&perf_scale.hello(SCREEN)).await?;
    let has_main = host
        .pump_until(Duration::from_secs(120), |host| host.toplevel().is_some())
        .await;
    let Some(claude) = host.toplevel().filter(|_| has_main) else {
        bail!("Claude Desktop's window did not appear at scale {scale}");
    };
    host.settle(Duration::from_secs(3), Duration::from_secs(60))
        .await;
    let out = env.path("desktop/perf");
    host.save_png(claude, &out.join(format!("claude-{scale}.png")))?;
    let (fits, size) = frame_fits(&host, claude, perf_scale);
    env.report.check(
        &format!("desktop-perf scale {scale}: frame size"),
        fits,
        size,
    );
    host.skip_pixels = true;
    let mut phases = Vec::new();
    let mut meter = Meter::new(env);

    let phase = timed(
        &mut host,
        &mut meter,
        runtime,
        "Claude idle",
        async |host| {
            host.pump_for(Duration::from_secs(8)).await;
            Ok((Vec::new(), String::new()))
        },
    )
    .await?;
    phases.push(phase);

    let phase = timed(
        &mut host,
        &mut meter,
        runtime,
        "Claude typing",
        async |host| {
            let inputs = type_into_claude(host, claude).await?;
            Ok((inputs, String::new()))
        },
    )
    .await?;
    phases.push(phase);

    let perf = spawn_app(&mut host, runtime).await?;
    host.send(&ToGuest::KeyboardFocus { id: Some(perf) })
        .await?;
    host.settle(Duration::from_secs(2), Duration::from_secs(20))
        .await;

    let phase = timed(
        &mut host,
        &mut meter,
        runtime,
        "conversation idle",
        async |host| {
            host.pump_for(Duration::from_secs(5)).await;
            Ok((Vec::new(), String::new()))
        },
    )
    .await?;
    phases.push(phase);

    let phase = timed(
        &mut host,
        &mut meter,
        runtime,
        "animated scroll",
        async |host| {
            let title = run_page(host, perf, KEY_F6, "perf auto done").await?;
            Ok((Vec::new(), title))
        },
    )
    .await?;
    phases.push(phase);

    tap(&mut host, KEY_F8).await?;
    host.settle(Duration::from_secs(1), Duration::from_secs(10))
        .await;
    let phase = timed(
        &mut host,
        &mut meter,
        runtime,
        "trackpad scroll",
        async |host| {
            let inputs = wheel(host, perf).await?;
            Ok((inputs, String::new()))
        },
    )
    .await?;
    phases.push(phase);

    let phase = timed(
        &mut host,
        &mut meter,
        runtime,
        "streaming reply",
        async |host| {
            let title = run_page(host, perf, KEY_F7, "perf stream done").await?;
            Ok((Vec::new(), title))
        },
    )
    .await?;
    phases.push(phase);

    tap(&mut host, KEY_F9).await?;
    host.settle(Duration::from_secs(1), Duration::from_secs(10))
        .await;
    let phase = timed(
        &mut host,
        &mut meter,
        runtime,
        "typing in the reply box",
        async |host| {
            let inputs = type_keys(host, TYPED).await?;
            Ok((inputs, String::new()))
        },
    )
    .await?;
    phases.push(phase);

    let phase = timed(
        &mut host,
        &mut meter,
        runtime,
        "window resize",
        async |host| {
            let inputs = resize(host, perf).await?;
            Ok((inputs, String::new()))
        },
    )
    .await?;
    phases.push(phase);

    let _ = guest::sh(runtime, "pkill -f cm-perf-app/cm-perf || true").await;
    host.eof().await?;
    host.pump_for(Duration::from_secs(8)).await;
    let ran = guest::sh(runtime, &format!("cat {log}")).await?;
    let report = perf_stats::report(scale, &host, &phases, &ran.stdout);
    std::fs::write(out.join(format!("timing-{scale}.log")), &ran.stdout)?;
    std::fs::write(
        out.join(format!("frames-{scale}.csv")),
        perf_stats::frames_csv(&host, &phases, &ran.stdout),
    )?;
    for phase in &phases {
        let slug: String = phase
            .name
            .chars()
            .map(|letter| {
                if letter.is_ascii_alphanumeric() {
                    letter
                } else {
                    '-'
                }
            })
            .collect();
        for index in phase.captured.clone() {
            perf_stats::save_capture(
                &out.join(format!("capture-{scale}-{slug}-{index}.bin")),
                &host.captured[index],
            )?;
        }
    }
    for line in report {
        env.report
            .note(&format!("desktop-perf scale {scale}"), line);
    }
    for phase in phases.iter().filter(|phase| phase.name.contains("scroll")) {
        if let Some(estimate) = perf_stats::scroll_copy(&host.captured[phase.captured.clone()]) {
            env.report.note(
                &format!(
                    "desktop-perf scale {scale}: {} as moved rows (estimate)",
                    phase.name
                ),
                estimate,
            );
        }
    }
    Ok(())
}

/// Runs `body` as one phase: its frames, inputs and the CPU it cost on both sides.
async fn timed(
    host: &mut Host,
    meter: &mut Meter,
    runtime: &InstanceRuntime,
    name: &str,
    body: impl AsyncFnOnce(&mut Host) -> anyhow::Result<(Vec<Instant>, String)>,
) -> anyhow::Result<Phase> {
    let before = meter.read(runtime).await;
    let start = Instant::now();
    let first_frame = host.frame_log.len();
    let first_capture = host.captured.len();
    host.capture_left = CAPTURED_PER_PHASE;
    let (inputs, note) = body(host).await?;
    host.capture_left = 0;
    let end = Instant::now();
    let after = meter.read(runtime).await;
    Ok(Phase {
        name: name.to_owned(),
        start,
        end,
        first_frame,
        last_frame: host.frame_log.len(),
        inputs,
        note,
        cpu: after.since(&before, end - start),
        captured: first_capture..host.captured.len(),
    })
}

pub(super) async fn tap(host: &mut Host, code: u32) -> anyhow::Result<Instant> {
    let at = Instant::now();
    host.send(&ToGuest::Key {
        code,
        pressed: true,
        time: None,
    })
    .await?;
    host.pump_for(Duration::from_millis(30)).await;
    host.send(&ToGuest::Key {
        code,
        pressed: false,
        time: None,
    })
    .await?;
    Ok(at)
}

/// Starts the stand-in conversation as a second client and waits for its window.
pub(super) async fn spawn_app(
    host: &mut Host,
    runtime: &InstanceRuntime,
) -> anyhow::Result<WindowId> {
    let script = format!(
        r#"d=$(ls -d /run/user/$(id -u)/cm-desktop.* /tmp/cm-desktop-$(id -u)/cm-desktop.* 2>/dev/null | head -1)
cd {APP_DIR} && WAYLAND_DISPLAY=$d/wayland-0 XDG_SESSION_TYPE=wayland NO_AT_BRIDGE=1 setsid -f ./cm-perf --ozone-platform=wayland --enable-wayland-ime --wayland-text-input-version=3 --disable-gpu --no-sandbox --user-data-dir=$HOME/.cache/cm-perf-profile >/tmp/cm-perf-app.log 2>&1 < /dev/null
echo started"#
    );
    let ran = guest::sh(runtime, &script).await?;
    if !ran.stdout.contains("started") {
        bail!("the perf app did not start: {}", ran.stderr);
    }
    let found = host
        .pump_until(Duration::from_secs(60), |host| ready_window(host).is_some())
        .await;
    if !found {
        let log = guest::sh(runtime, "tail -20 /tmp/cm-perf-app.log").await?;
        bail!("the perf app's window did not appear: {}", log.stdout);
    }
    ready_window(host).context("perf window")
}

fn ready_window(host: &Host) -> Option<WindowId> {
    host.windows
        .iter()
        .find(|(_, window)| window.frames > 0 && window.title.as_deref() == Some("perf ready"))
        .map(|(id, _)| *id)
}

pub(super) fn title_of(host: &Host, id: WindowId) -> String {
    host.windows
        .get(&id)
        .and_then(|window| window.title.clone())
        .unwrap_or_default()
}

/// Presses `key` in the page and waits for its report in the title.
async fn run_page(host: &mut Host, id: WindowId, key: u32, done: &str) -> anyhow::Result<String> {
    tap(host, key).await?;
    let finished = host
        .pump_until(Duration::from_secs(30), |host| {
            title_of(host, id).starts_with(done)
        })
        .await;
    if !finished {
        bail!("the page did not finish ({:?})", title_of(host, id));
    }
    Ok(title_of(host, id))
}

/// A two-finger scroll down the conversation at 120 events a second, 12 px each (1440 px/s).
async fn wheel(host: &mut Host, id: WindowId) -> anyhow::Result<Vec<Instant>> {
    let (_, _, width, height) = host.windows[&id].rect;
    let (x, y) = (f64::from(width) / 2.0, f64::from(height) / 2.0);
    host.send(&ToGuest::PointerMotion {
        id,
        x,
        y,
        time: None,
        trail: Vec::new(),
    })
    .await?;
    host.pump_for(Duration::from_millis(200)).await;
    let mut inputs = Vec::new();
    let mut tick = tokio::time::interval(Duration::from_micros(8_333));
    for _ in 0..360 {
        tick.tick().await;
        inputs.push(Instant::now());
        host.send(&ToGuest::Scroll {
            id,
            dx: 0.0,
            dy: 12.0,
            discrete: false,
        })
        .await?;
        host.pump_for(Duration::from_micros(500)).await;
    }
    host.settle(Duration::from_millis(500), Duration::from_secs(5))
        .await;
    Ok(inputs)
}

/// Keys at 15 a second, a quick typist's pace.
async fn type_keys(host: &mut Host, keys: &[u32]) -> anyhow::Result<Vec<Instant>> {
    let mut inputs = Vec::new();
    for code in keys {
        inputs.push(tap(host, *code).await?);
        host.pump_for(Duration::from_millis(37)).await;
    }
    host.settle(Duration::from_millis(500), Duration::from_secs(5))
        .await;
    Ok(inputs)
}

/// Claude's sign-in page: Tab to the first text field, then type.
async fn type_into_claude(host: &mut Host, id: WindowId) -> anyhow::Result<Vec<Instant>> {
    host.send(&ToGuest::KeyboardFocus { id: Some(id) }).await?;
    for _ in 0..12 {
        let since = host.messages.len();
        tap(host, 15).await?;
        host.pump_for(Duration::from_millis(400)).await;
        let is_field = host
            .messages_since(since)
            .iter()
            .any(|message| matches!(message, ToHost::TextInput { active: true, .. }));
        if is_field {
            break;
        }
    }
    let inputs = type_keys(host, TYPED).await?;
    input::tap(host, input::KEY_A, &[input::KEY_LEFTCTRL]).await?;
    tap(host, 14).await?;
    host.settle(Duration::from_millis(500), Duration::from_secs(5))
        .await;
    Ok(inputs)
}

/// Drags the window's right edge in and out at 60 steps a second for two seconds.
async fn resize(host: &mut Host, id: WindowId) -> anyhow::Result<Vec<Instant>> {
    let (_, _, width, height) = host.windows[&id].rect;
    let mut inputs = Vec::new();
    let mut tick = tokio::time::interval(Duration::from_micros(16_667));
    for step in 0..120u32 {
        tick.tick().await;
        let offset = if step < 60 {
            step * 4
        } else {
            (120 - step) * 4
        };
        inputs.push(Instant::now());
        host.send(&ToGuest::Configure {
            id,
            width: width - offset,
            height,
            activated: true,
            maximized: false,
            fullscreen: false,
        })
        .await?;
        host.pump_for(Duration::from_millis(1)).await;
    }
    host.send(&ToGuest::Configure {
        id,
        width,
        height,
        activated: true,
        maximized: false,
        fullscreen: false,
    })
    .await?;
    host.settle(Duration::from_millis(700), Duration::from_secs(10))
        .await;
    Ok(inputs)
}

/// CPU time on both sides: QEMU and this test on the Mac, every process in Linux.
struct Meter {
    qemu: Vec<u32>,
}

#[derive(Debug, Default, Clone)]
pub struct CpuReading {
    pub qemu: f64,
    pub harness: f64,
    /// Seconds of CPU per process name in Linux, and Linux's busy and total ticks.
    pub guest: Vec<(String, f64)>,
    pub busy_ticks: u64,
    pub total_ticks: u64,
}

impl Meter {
    fn new(env: &Env) -> Self {
        Self {
            qemu: env.account_qemu(),
        }
    }

    async fn read(&mut self, runtime: &InstanceRuntime) -> CpuReading {
        let qemu = self.qemu.iter().filter_map(|pid| cpu_seconds(*pid)).sum();
        let harness = cpu_seconds(std::process::id()).unwrap_or_default();
        let script = r#"python3 - <<'PY'
import os
hz = os.sysconf('SC_CLK_TCK')
names = {}
for pid in os.listdir('/proc'):
    if not pid.isdigit():
        continue
    try:
        stat = open(f'/proc/{pid}/stat').read()
    except OSError:
        continue
    name = stat[stat.index('(') + 1:stat.rindex(')')]
    fields = stat[stat.rindex(')') + 2:].split()
    names[name] = names.get(name, 0) + int(fields[11]) + int(fields[12])
cpu = open('/proc/stat').readline().split()[1:]
values = [int(value) for value in cpu]
print('ticks', sum(values) - values[3] - values[4], sum(values))
for name, ticks in names.items():
    print('proc', ticks / hz, name)
PY"#;
        let mut reading = CpuReading {
            qemu,
            harness,
            ..CpuReading::default()
        };
        if let Ok(ran) = guest::sh(runtime, script).await {
            for line in ran.stdout.lines() {
                let mut words = line.splitn(3, ' ');
                match (words.next(), words.next(), words.next()) {
                    (Some("ticks"), Some(busy), Some(total)) => {
                        reading.busy_ticks = busy.parse().unwrap_or_default();
                        reading.total_ticks = total.parse().unwrap_or_default();
                    }
                    (Some("proc"), Some(seconds), Some(name)) => {
                        reading
                            .guest
                            .push((name.to_owned(), seconds.parse().unwrap_or_default()));
                    }
                    _ => {}
                }
            }
        }
        reading
    }
}

impl CpuReading {
    fn since(&self, before: &Self, span: Duration) -> perf_stats::Cpu {
        let seconds = span.as_secs_f64().max(0.001);
        let mut guest: Vec<(String, f64)> = self
            .guest
            .iter()
            .map(|(name, after)| {
                let earlier = before
                    .guest
                    .iter()
                    .find(|(other, _)| other == name)
                    .map_or(0.0, |(_, value)| *value);
                (name.clone(), (after - earlier) * 100.0 / seconds)
            })
            .filter(|(_, percent)| *percent >= 1.0)
            .collect();
        guest.sort_by(|a, b| b.1.total_cmp(&a.1));
        let total = self.total_ticks.saturating_sub(before.total_ticks).max(1);
        perf_stats::Cpu {
            qemu: (self.qemu - before.qemu) * 100.0 / seconds,
            harness: (self.harness - before.harness) * 100.0 / seconds,
            linux_busy: self.busy_ticks.saturating_sub(before.busy_ticks) as f64 * 100.0
                / total as f64,
            guest,
        }
    }
}

/// Frames a window may have unanswered: `E2E_PERF_IN_FLIGHT`, or the most the wire allows.
fn perf_in_flight() -> u32 {
    std::env::var("E2E_PERF_IN_FLIGHT")
        .ok()
        .and_then(|count| count.parse().ok())
        .unwrap_or(cm_desktop_wire::MAX_FRAMES_IN_FLIGHT)
        .clamp(1, cm_desktop_wire::MAX_FRAMES_IN_FLIGHT)
}

/// How long the stand-in page takes per frame: `E2E_PERF_PAGE_MS`, or none.
fn page_time() -> Duration {
    env_ms("E2E_PERF_PAGE_MS")
}

/// Milliseconds from the environment, fractions allowed; none when unset or not a number.
fn env_ms(name: &str) -> Duration {
    std::env::var(name)
        .ok()
        .and_then(|ms| ms.parse::<f64>().ok())
        .filter(|ms| ms.is_finite() && *ms >= 0.0)
        .map_or(Duration::ZERO, |ms| Duration::from_secs_f64(ms / 1000.0))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn takes_a_list_of_scales_only_when_every_entry_is_one() {
        let scales = perf_scales("2, 1.25,1").unwrap();
        let labels: Vec<&str> = scales.iter().map(|scale| scale.label.as_str()).collect();
        assert_eq!(labels, ["2", "1.25", "1"]);
        assert_eq!(scales[1].scale_120, Some(150));
        for list in ["1,25", "2,", "1.25;2", "0.5", "x"] {
            let error = perf_scales(list).unwrap_err().to_string();
            assert!(error.starts_with("E2E_PERF_SCALES: "), "{list}: {error}");
        }
    }
}
