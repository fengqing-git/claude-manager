//! What one account costs the Mac over a typical day: QEMU's physical footprint (Activity
//! Monitor's "Memory"), its CPU and wakeups, and how Linux splits its memory, first booted and
//! idle, then with `claude` open while files are read and written and for twelve quiet minutes
//! after (past `memory_trim`'s ten), then after everyone leaves. About 35 minutes
//! (`E2E_BOOTED_SECS`, `E2E_IN_USE_QUIET_SECS` and `E2E_AFTER_USE_SECS` shorten the waits, 120,
//! 720 and 780 s by default). Each sample has QEMU's footprint, what Activity Monitor shows,
//! next to its dirty memory (`footprint --vmObjectDirty`), what it really costs.
//! `E2E_MEMORY_MIB` / `E2E_CPUS` size the VM. `E2E_CLAUDE_BINARY` names a
//! Linux `claude` downloaded on the Mac, copied in before provisioning gets to it, for networks
//! where Linux downloads it too slowly (with `E2E_SYSTEM_DNS=1` the installer fails at once and
//! its next try finds the copy).
//!
//! To compare: `E2E_REPORTING_ORDER` sets Linux's `page_reporting_order` by hand, and
//! `E2E_THEN_REPORTING_ORDER` another one after the quiet time, for what the same Linux gives
//! back and costs then; `E2E_QUIET_CPU_SECS` reads the quiet CPU over more than a minute;
//! `E2E_SHARE_DIRS` shares a made-up project tree of about that many folders, whose
//! files Linux looks up after the workload and then forgets, as when it needs the memory;
//! `E2E_WORKLOAD` names a shell script on the Mac to run instead of the workload, such as a
//! large build.
//!
//! While nobody uses the account the samples only look at QEMU from the Mac: a command inside
//! Linux would count as activity and restart the idle countdown.

use std::fmt::Write as _;
use std::path::PathBuf;
use std::time::{Duration, Instant};

use anyhow::{Context, bail};
use cm_instance::{ExitStatus, InstanceRuntime, SessionCommand, SessionEvent, SessionRequest};
use tokio::io::AsyncReadExt;

use crate::env::{self, Env};
use crate::guest::{self, Terminal};
use crate::periodic::{number, share_made_up_tree};
use crate::timeline::Timeline;

const BOOTED: Duration = Duration::from_secs(2 * 60);
const IN_USE_QUIET: Duration = Duration::from_secs(12 * 60);
const AFTER_USE: Duration = Duration::from_secs(13 * 60);
const SAMPLE_EVERY: Duration = Duration::from_secs(30);
const QUIET_CPU: Duration = Duration::from_secs(60);

/// Reads every file under /usr and /var/lib, writes and deletes 1 GiB, and has a program
/// allocate, touch and free 1.5 GiB: page cache, dirty pages and anonymous memory.
const WORKLOAD: &str = r#"set -e
tar -cf - /usr /var/lib /home 2>/dev/null | wc -c
dd if=/dev/urandom of=/var/tmp/cm-footprint bs=1M count=1024 status=none
sync
rm -f /var/tmp/cm-footprint
python3 -c '
import mmap
n = 1536 << 20
m = mmap.mmap(-1, n)
for off in range(0, n, 1 << 20):
    m[off:off + (1 << 20)] = b"\x5a" * (1 << 20)
'
"#;

const GUEST: &str = "cat /proc/meminfo; echo ---; cat /proc/buddyinfo; echo ---; ps -eo rss=,comm= --sort=-rss | head -6";

pub async fn footprint(
    env: &mut Env,
    runtime: &InstanceRuntime,
    _: &Timeline,
) -> anyhow::Result<()> {
    if let Some(binary) = std::env::var_os("E2E_CLAUDE_BINARY") {
        copy_claude(runtime, &PathBuf::from(binary)).await?;
    }
    crate::wait_provisioned(runtime).await?;
    let [qemu] = env.account_qemu()[..] else {
        bail!("expected exactly one QEMU started by this test");
    };
    let helper = env.helper_pid().context("no helper process")?;
    let mut log = Log::new(env.path("footprint.tsv"))?;
    let workload = match std::env::var_os("E2E_WORKLOAD") {
        Some(script) => std::fs::read_to_string(script).context("E2E_WORKLOAD")?,
        None => WORKLOAD.to_owned(),
    };
    if let Some(order) = number("E2E_REPORTING_ORDER") {
        report_from(runtime, order).await?;
    }
    let shared = match number("E2E_SHARE_DIRS") {
        Some(dirs) => Some(share_made_up_tree(env, runtime, dirs).await?),
        None => None,
    };

    let booted = seconds("E2E_BOOTED_SECS").unwrap_or(BOOTED);
    tokio::time::sleep(booted / 2).await;
    log.host_and_guest(runtime, qemu, helper, "booted").await?;
    let idle_cpu = host_window(qemu, helper, booted).await?;
    log.line(&format!("booted, idle {} s\t{idle_cpu}", booted.as_secs()))?;

    let has_claude = guest::sh(runtime, "command -v claude")
        .await?
        .status
        .is_success();
    let mut claude = if has_claude {
        // As the app opens it, through the launcher, from the Linux home (this test shares no
        // Mac folder).
        let home = guest::sh(runtime, "printf %s \"$HOME\"").await?.stdout;
        Terminal::open(
            runtime,
            SessionCommand::Claude(Vec::new()),
            PathBuf::from(home),
            (120, 40),
        )
        .await?
    } else {
        // Without Claude Code (provisioning gave up), an open session still makes the account
        // "in use".
        let sleep = SessionCommand::Exec(vec!["sleep".into(), "100000".into()]);
        Terminal::open(runtime, sleep, PathBuf::from("/"), (120, 40)).await?
    };
    claude.pump_for(Duration::from_secs(20)).await;
    still_open(&claude)?;
    let label = if has_claude {
        "claude open"
    } else {
        "session open (no claude)"
    };
    log.host_and_guest(runtime, qemu, helper, label).await?;

    let started = Instant::now();
    let cpu = env::cpu_seconds(qemu).unwrap_or_default();
    succeeded(guest::sh(runtime, &workload).await?)?;
    let done = format!(
        "workload done in {:.0} s, QEMU CPU {:.0} s",
        started.elapsed().as_secs_f64(),
        env::cpu_seconds(qemu).unwrap_or_default() - cpu
    );
    log.host_and_guest(runtime, qemu, helper, &done).await?;
    if let Some(project) = shared {
        let folder = cm_guest::quote(&project.path.to_string_lossy());
        let look = format!("find {folder} -type f -size +0 | wc -l");
        let files = succeeded(guest::sh(runtime, &look).await?)?.stdout;
        let looked_up = format!("{} shared files looked up", files.trim());
        log.host_and_guest(runtime, qemu, helper, &looked_up)
            .await?;
        succeeded(guest::root(runtime, "echo 2 > /proc/sys/vm/drop_caches").await?)?;
        log.host_and_guest(runtime, qemu, helper, "and forgotten")
            .await?;
    }

    let quiet = Instant::now();
    let in_use_quiet = seconds("E2E_IN_USE_QUIET_SECS").unwrap_or(IN_USE_QUIET);
    while quiet.elapsed() < in_use_quiet {
        claude.pump_for(SAMPLE_EVERY).await;
        still_open(&claude)?;
        log.host(
            qemu,
            helper,
            &format!("in use, quiet {:.0} s", quiet.elapsed().as_secs_f64()),
        )?;
    }
    let watched = seconds("E2E_QUIET_CPU_SECS").unwrap_or(QUIET_CPU);
    let quiet_cpu = host_window(qemu, helper, watched).await?;
    log.line(&format!(
        "in use, quiet {} s\t{quiet_cpu}",
        watched.as_secs()
    ))?;
    log.host_and_guest(runtime, qemu, helper, "in use, end")
        .await?;
    if let Some(order) = number("E2E_THEN_REPORTING_ORDER") {
        report_from(runtime, order).await?;
        for _ in 0..4 {
            claude.pump_for(SAMPLE_EVERY).await;
            log.host(qemu, helper, &format!("reporting from order {order}"))?;
        }
        let quiet_cpu = host_window(qemu, helper, watched).await?;
        log.line(&format!(
            "reporting from order {order}, quiet {} s\t{quiet_cpu}",
            watched.as_secs()
        ))?;
        log.host_and_guest(runtime, qemu, helper, "in use, end")
            .await?;
    }

    drop(claude);
    let left = Instant::now();
    let after_use = seconds("E2E_AFTER_USE_SECS").unwrap_or(AFTER_USE);
    while left.elapsed() < after_use {
        tokio::time::sleep(SAMPLE_EVERY).await;
        log.host(
            qemu,
            helper,
            &format!("nobody, {:.0} s", left.elapsed().as_secs_f64()),
        )?;
    }
    let idle_cpu = host_window(qemu, helper, Duration::from_secs(60)).await?;
    log.line(&format!("nobody, 60 s\t{idle_cpu}"))?;
    log.host_and_guest(runtime, qemu, helper, "nobody, end")
        .await?;
    env.report.note("footprint", log.text);
    Ok(())
}

/// Linux reports free blocks of 4 KiB << `order` and more from now on.
async fn report_from(runtime: &InstanceRuntime, order: u64) -> anyhow::Result<()> {
    let file = "/sys/module/page_reporting/parameters/page_reporting_order";
    succeeded(guest::root(runtime, &format!("echo {order} > {file}")).await?)?;
    Ok(())
}

fn seconds(name: &str) -> Option<Duration> {
    number(name).map(Duration::from_secs)
}

fn succeeded(ran: guest::Ran) -> anyhow::Result<guest::Ran> {
    if !ran.status.is_success() {
        bail!("a command in Linux failed: {}", ran.stderr);
    }
    Ok(ran)
}

/// The measurement assumes someone is using the account the whole time.
fn still_open(terminal: &Terminal) -> anyhow::Result<()> {
    let Some(status) = &terminal.status else {
        return Ok(());
    };
    let screen: Vec<char> = crate::sessions::printable(&terminal.text())
        .chars()
        .collect();
    let tail: String = screen[screen.len().saturating_sub(1500)..].iter().collect();
    bail!("the session ended early ({status:?}):\n{tail}")
}

async fn copy_claude(runtime: &InstanceRuntime, binary: &std::path::Path) -> anyhow::Result<()> {
    const SCRIPT: &str = r#"set -e
mkdir -p "$HOME/.local/bin"
cat > "$HOME/.local/bin/claude.part"
chmod 755 "$HOME/.local/bin/claude.part"
mv "$HOME/.local/bin/claude.part" "$HOME/.local/bin/claude"
"$HOME/.local/bin/claude" --version"#;
    let mut session = runtime
        .open_session(SessionRequest {
            cwd: "/".into(),
            command: SessionCommand::Exec(vec!["sh".into(), "-c".into(), SCRIPT.into()]),
            pty: None,
            env: Vec::new(),
            is_task: false,
        })
        .await?;
    let input = session.input().clone();
    let mut file = tokio::fs::File::open(binary).await?;
    let writing = tokio::spawn(async move {
        let mut buffer = vec![0; 256 << 10];
        loop {
            let read = file.read(&mut buffer).await?;
            if read == 0 {
                break;
            }
            input.write(buffer[..read].to_vec()).await?;
        }
        input.eof().await?;
        anyhow::Ok(())
    });
    let mut output = Vec::new();
    let status = loop {
        match session.recv().await {
            Some(SessionEvent::Stdout(bytes) | SessionEvent::Stderr(bytes)) => {
                output.extend_from_slice(&bytes);
            }
            Some(SessionEvent::Exit(status)) => break status,
            None => break ExitStatus::Lost,
            Some(_) => {}
        }
    };
    writing.await??;
    if status != ExitStatus::Code(0) {
        bail!(
            "copying claude failed: {}",
            String::from_utf8_lossy(&output)
        );
    }
    println!(
        "claude copied in: {}",
        String::from_utf8_lossy(&output).trim()
    );
    Ok(())
}

struct Log {
    file: PathBuf,
    text: String,
}

impl Log {
    fn new(file: PathBuf) -> anyhow::Result<Self> {
        let text =
            "phase\tQEMU footprint MiB\tQEMU dirty MiB\tQEMU RSS MiB\thelper footprint MiB\tguest\n".to_owned();
        std::fs::write(&file, &text)?;
        Ok(Self { file, text })
    }

    fn line(&mut self, line: &str) -> anyhow::Result<()> {
        use std::io::Write as _;
        println!("{line}");
        self.text.push_str(line);
        self.text.push('\n');
        let mut file = std::fs::OpenOptions::new().append(true).open(&self.file)?;
        writeln!(file, "{line}")?;
        Ok(())
    }

    fn host(&mut self, qemu: u32, helper: u32, phase: &str) -> anyhow::Result<()> {
        let line = format!("{phase}\t{}", host_columns(qemu, helper)?);
        self.line(&line)
    }

    async fn host_and_guest(
        &mut self,
        runtime: &InstanceRuntime,
        qemu: u32,
        helper: u32,
        phase: &str,
    ) -> anyhow::Result<()> {
        let ran = guest::sh(runtime, GUEST).await?;
        let mut parts = ran.stdout.split("---\n");
        let [meminfo, buddyinfo, top] = [(); 3].map(|()| parts.next().unwrap_or_default());
        let top = top
            .lines()
            .map(|line| {
                let mut words = line.split_whitespace();
                let rss = words
                    .next()
                    .and_then(|kib| kib.parse::<u64>().ok())
                    .unwrap_or(0);
                format!("{} {}M", words.next().unwrap_or("?"), rss >> 10)
            })
            .collect::<Vec<_>>()
            .join(", ");
        let line = format!(
            "{phase}\t{}\t{}, below 16K {}M, below 128K {}M | top: {top}",
            host_columns(qemu, helper)?,
            guest_columns(meminfo),
            free_below(buddyinfo, 2),
            free_below(buddyinfo, 5)
        );
        self.line(&line)
    }
}

fn host_columns(qemu: u32, helper: u32) -> anyhow::Result<String> {
    let dirty = crate::charge::dirty_mib(qemu)?;
    let qemu = usage(qemu)?;
    let helper = usage(helper)?;
    Ok(format!(
        "{}\t{dirty}\t{}\t{}",
        qemu.ri_phys_footprint >> 20,
        qemu.ri_resident_size >> 20,
        helper.ri_phys_footprint >> 20
    ))
}

fn guest_columns(meminfo: &str) -> String {
    let kib = |key: &str| {
        meminfo
            .lines()
            .find_map(|line| line.strip_prefix(key)?.strip_prefix(':'))
            .and_then(|rest| rest.split_whitespace().next()?.parse::<u64>().ok())
            .unwrap_or(0)
    };
    let mut text = String::new();
    for (label, key) in [
        ("total", "MemTotal"),
        ("free", "MemFree"),
        ("available", "MemAvailable"),
        ("anon", "AnonPages"),
        ("file", "Cached"),
        ("shmem", "Shmem"),
        ("slab", "Slab"),
        ("kernel stack", "KernelStack"),
        ("page tables", "PageTables"),
    ] {
        let _ = write!(text, "{label} {}M ", kib(key) >> 10);
    }
    text.trim_end().to_owned()
}

/// MiB of free memory in blocks smaller than 4 KiB << `order`.
fn free_below(buddyinfo: &str, order: usize) -> u64 {
    let pages: u64 = buddyinfo
        .lines()
        .flat_map(|line| line.split_whitespace().skip(4).take(order).enumerate())
        .filter_map(|(order, blocks)| Some(blocks.parse::<u64>().ok()? << order))
        .sum();
    pages >> 8
}

/// CPU share and wakeups per second of QEMU and the helper over `period`, without touching
/// Linux.
async fn host_window(qemu: u32, helper: u32, period: Duration) -> anyhow::Result<String> {
    let before = (
        env::cpu_seconds(qemu),
        env::cpu_seconds(helper),
        wakeups(qemu)?,
        wakeups(helper)?,
    );
    tokio::time::sleep(period).await;
    let after = (
        env::cpu_seconds(qemu),
        env::cpu_seconds(helper),
        wakeups(qemu)?,
        wakeups(helper)?,
    );
    let seconds = period.as_secs_f64();
    let share = |before: Option<f64>, after: Option<f64>| match (before, after) {
        (Some(before), Some(after)) => format!("{:.2}%", (after - before) / seconds * 100.0),
        _ => "?".to_owned(),
    };
    Ok(format!(
        "QEMU CPU {} {:.0} idle wakeups/s; helper CPU {} {:.0} idle wakeups/s; QEMU footprint {} MiB",
        share(before.0, after.0),
        after.2.saturating_sub(before.2) as f64 / seconds,
        share(before.1, after.1),
        after.3.saturating_sub(before.3) as f64 / seconds,
        usage(qemu)?.ri_phys_footprint >> 20
    ))
}

/// Activity Monitor's "Idle Wake Ups".
fn wakeups(pid: u32) -> anyhow::Result<u64> {
    Ok(usage(pid)?.ri_pkg_idle_wkups)
}

#[allow(unsafe_code)] // proc_pid_rusage fills a plain struct of counters.
pub fn usage(pid: u32) -> anyhow::Result<libc::rusage_info_v4> {
    // SAFETY: an all-zero rusage_info_v4 is valid; the call writes at most its size.
    let mut info: libc::rusage_info_v4 = unsafe { std::mem::zeroed() };
    let pid = i32::try_from(pid).context("pid")?;
    // SAFETY: the buffer is a live rusage_info_v4, the struct RUSAGE_INFO_V4 asks for.
    let result = unsafe {
        libc::proc_pid_rusage(
            pid,
            libc::RUSAGE_INFO_V4,
            (&raw mut info).cast::<libc::rusage_info_t>(),
        )
    };
    if result != 0 {
        bail!(
            "cannot read the memory of {pid}: {}",
            std::io::Error::last_os_error()
        );
    }
    Ok(info)
}
