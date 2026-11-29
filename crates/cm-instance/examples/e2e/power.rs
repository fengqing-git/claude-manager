//! Creating, booting, provisioning, idling, waking and stopping.

use std::path::PathBuf;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use anyhow::Context;
use cm_instance::{
    BootPhase, ExitStatus, InstanceRuntime, InstanceState, ProvisionStep, Provisioning,
    SessionCommand, StopCause, StopMode,
};

use crate::env::{self, Env};
use crate::guest::{self, Terminal};
use crate::timeline::Timeline;

const PROVISION_LIMIT: Duration = Duration::from_secs(45 * 60);

pub async fn create(env: &mut Env) -> anyhow::Result<()> {
    env.reset_instance()?;
    let runtime = env.runtime(0);
    let started = Instant::now();
    runtime.create().await?;
    let disk = env.path(&format!("instances/{}/vm/disk.img", env.id));
    let size = std::fs::metadata(&disk)?.len();
    env.report.check(
        "create",
        true,
        format!(
            "keys, disk ({} GiB, cloned) and seed in {} ms",
            size >> 30,
            started.elapsed().as_millis()
        ),
    );
    Ok(())
}

/// Boots and reports how long each phase took.
pub async fn boot(
    env: &mut Env,
    runtime: &InstanceRuntime,
    name: &str,
) -> anyhow::Result<Timeline> {
    let timeline = Timeline::follow(runtime);
    let started = Instant::now();
    let result = runtime.ensure_ready().await;
    let ready = result.is_ok().then(|| started.elapsed());
    let ssh = timeline.first(|state| {
        matches!(
            state,
            InstanceState::Booting(BootPhase::CloudInit | BootPhase::Preparing)
        )
    });
    let cloud_init = timeline
        .first(|state| matches!(state, InstanceState::Booting(BootPhase::CloudInit)))
        .and(timeline.first(|state| matches!(state, InstanceState::Booting(BootPhase::Preparing))));
    let seconds =
        |at: Option<Duration>| at.map_or("-".to_owned(), |at| format!("{:.2}s", at.as_secs_f64()));
    let detail = format!(
        "SSH {} · cloud-init done {} · ready {}",
        seconds(ssh),
        seconds(cloud_init),
        seconds(ready)
    );
    if let Err(error) = &result {
        env.report.check(
            name,
            false,
            format!("{error:#} ({detail})\n{}", timeline.describe()),
        );
    } else {
        env.report.check(name, true, detail);
    }
    result?;
    Ok(timeline)
}

pub async fn provision(
    env: &mut Env,
    runtime: &InstanceRuntime,
    timeline: &Timeline,
) -> anyhow::Result<()> {
    let watch = crate::install::follow(runtime);
    let mut state = runtime.state();
    let outcome = tokio::time::timeout(
        PROVISION_LIMIT,
        state.wait_for(|state| {
            matches!(
                state,
                InstanceState::Ready {
                    provisioning: Provisioning::Done | Provisioning::Failed(_)
                }
            ) || !state.is_ready()
        }),
    )
    .await
    .context("provisioning did not finish")??
    .clone();
    let step = |wanted: ProvisionStep| {
        timeline.first(|state| {
            matches!(state, InstanceState::Ready { provisioning: Provisioning::Running(step) } if *step == wanted)
        })
    };
    let done = Some(timeline.elapsed());
    let span = |from: Option<Duration>, to: Option<Duration>| match (from, to) {
        (Some(from), Some(to)) => format!("{:.1}s", (to - from).as_secs_f64()),
        _ => "-".into(),
    };
    let packages = step(ProvisionStep::Packages);
    let claude = step(ProvisionStep::ClaudeCode);
    env.report.check(
        "provision",
        matches!(
            outcome,
            InstanceState::Ready {
                provisioning: Provisioning::Done
            }
        ),
        format!(
            "system {} · apt {} · Claude Code install {} · total {} ({outcome:?})",
            span(step(ProvisionStep::System), packages),
            span(packages, claude),
            span(claude, done),
            span(timeline.first(InstanceState::is_ready), done),
        ),
    );
    let installed_now = claude.is_some();
    env.report.note("Claude Code download", watch.summary());
    if installed_now {
        env.report.check(
            "install progress published",
            watch.updates() > 0,
            format!("{} updates", watch.updates()),
        );
    }
    if std::env::var("E2E_SOCKS_ARGS").is_ok_and(|args| args.contains("--stall-once")) {
        let retries = watch.retries();
        env.report.check(
            "a stalled download is retried",
            retries.iter().any(|text| text.contains("stalled")),
            format!("{retries:?}"),
        );
    }
    drop(watch);
    let status = guest::sh(runtime, "cloud-init status --long").await?;
    env.report.check(
        "cloud-init status: done",
        status.stdout.starts_with("status: done\n") && status.stdout.contains("errors: []"),
        status
            .stdout
            .lines()
            .take(3)
            .collect::<Vec<_>>()
            .join(" | "),
    );
    let mut terminal = Terminal::open(
        runtime,
        SessionCommand::Claude(vec!["--version".into()]),
        PathBuf::from("/"),
        (100, 30),
    )
    .await?;
    let status = terminal.wait_exit(Duration::from_secs(60)).await;
    let text = terminal.text();
    let version = text
        .lines()
        .find(|line| line.contains("(Claude Code)"))
        .unwrap_or("")
        .trim();
    env.report.check(
        "claude --version (PTY)",
        status == Some(ExitStatus::Code(0)) && !version.is_empty(),
        format!("{version:?}, {status:?}"),
    );
    Ok(())
}

pub async fn stop(env: &mut Env, runtime: &InstanceRuntime) -> anyhow::Result<()> {
    let started = Instant::now();
    runtime.stop(StopMode::Graceful).await?;
    let elapsed = started.elapsed();
    let state = runtime.state().borrow().clone();
    let helper = env.helper_pid();
    env.report.check(
        "graceful stop",
        state == InstanceState::Stopped(StopCause::Requested) && helper.is_none(),
        format!(
            "{:.2}s, state {state:?}, helper left: {helper:?}",
            elapsed.as_secs_f64()
        ),
    );
    Ok(())
}

/// Second and later boots must reach SSH within 5 s.
pub async fn second_boot(env: &mut Env, runtime: &InstanceRuntime) -> anyhow::Result<()> {
    let timeline = boot(env, runtime, "second boot").await?;
    let ssh = timeline
        .first(|state| matches!(state, InstanceState::Booting(BootPhase::Preparing)))
        .unwrap_or(Duration::MAX);
    env.report.check(
        "second boot SSH ≤ 5 s",
        ssh <= Duration::from_secs(5),
        format!("{:.2}s from ensure_ready to SSH", ssh.as_secs_f64()),
    );
    Ok(())
}

pub async fn idle(env: &mut Env) -> anyhow::Result<()> {
    let runtime = env.runtime(1);
    boot(env, &runtime, "boot (idle test, 1 minute)").await?;
    let mut state = runtime.state();
    state
        .wait_for(|state| {
            matches!(
                state,
                InstanceState::Ready {
                    provisioning: Provisioning::Done
                }
            )
        })
        .await?;
    let started = Instant::now();
    let stopped = tokio::time::timeout(
        Duration::from_secs(180),
        state.wait_for(|state| *state == InstanceState::Stopped(StopCause::Idle)),
    )
    .await;
    let elapsed = started.elapsed();
    env.report.check(
        "idle stop after 1 minute",
        stopped.is_ok() && (Duration::from_secs(60)..Duration::from_secs(90)).contains(&elapsed),
        format!(
            "stopped {:.1}s after becoming idle; helper left: {:?}",
            elapsed.as_secs_f64(),
            env.helper_pid()
        ),
    );
    Ok(())
}

pub async fn wake(env: &mut Env, runtime: &InstanceRuntime) -> anyhow::Result<()> {
    // timesyncd re-syncs from the gateway's SNTP as soon as the clock is set
    // by hand, so it is paused to see what the resume handling alone does.
    guest::root(runtime, "date -u -s '2001-01-01 00:00:00' >/dev/null").await?;
    let resynced = guest_skew(runtime).await?;
    guest::root(
        runtime,
        "systemctl stop systemd-timesyncd && date -u -s '2001-01-01 00:00:00' >/dev/null",
    )
    .await?;
    let skewed = guest_skew(runtime).await?;
    let started = Instant::now();
    runtime.host_resumed(Duration::from_secs(1800)).await;
    let elapsed = started.elapsed();
    let fixed = guest_skew(runtime).await?;
    guest::root(runtime, "systemctl start systemd-timesyncd").await?;
    env.report.note(
        "timesyncd via the gateway's SNTP",
        format!("a clock set back by hand was corrected to {resynced:.3}s at once"),
    );
    env.report.check(
        "simulated wake fixes the guest clock",
        skewed.abs() > 1e8 && fixed.abs() <= 2.0,
        format!(
            "skew before {skewed:.0}s, after {fixed:.3}s; resume handling took {} ms",
            elapsed.as_millis()
        ),
    );
    Ok(())
}

/// Guest clock minus Mac clock, in seconds.
async fn guest_skew(runtime: &InstanceRuntime) -> anyhow::Result<f64> {
    let ran = guest::sh(runtime, "date +%s.%N").await?;
    let guest: f64 = ran.stdout.trim().parse().context("guest date")?;
    let host = SystemTime::now().duration_since(UNIX_EPOCH)?.as_secs_f64();
    Ok(guest - host)
}

/// Dropping the runtime is what a daemon crash looks like: the VM must go within 2 s.
pub async fn drop_runtime(env: &mut Env) -> anyhow::Result<()> {
    let runtime = env.runtime(0);
    boot(env, &runtime, "boot (drop test)").await?;
    let helper = env.helper_pid().context("no helper process")?;
    let qemu = env.our_qemu_processes();
    let started = Instant::now();
    drop(runtime);
    let deadline = started + Duration::from_secs(5);
    let mut helper_gone = None;
    let mut qemu_gone = None;
    while Instant::now() < deadline && (helper_gone.is_none() || qemu_gone.is_none()) {
        let is_helper_gone = env::process_state(helper).is_none_or(|state| state.starts_with('Z'));
        if helper_gone.is_none() && is_helper_gone {
            helper_gone = Some(started.elapsed());
        }
        if qemu_gone.is_none() && qemu.iter().all(|pid| env::process_state(*pid).is_none()) {
            qemu_gone = Some(started.elapsed());
        }
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
    let within = |gone: Option<Duration>| gone.is_some_and(|gone| gone <= Duration::from_secs(2));
    env.report.check(
        "drop stops the VM within 2 s",
        within(helper_gone) && within(qemu_gone),
        format!(
            "helper {helper} gone after {helper_gone:?}, QEMU processes {qemu:?} gone after {qemu_gone:?}; helpers left: {:?}",
            env.helper_pid()
        ),
    );
    Ok(())
}

/// The helper dying is a crash: `Failed(Crashed)`, and Failed can start again.
/// Then Linux powers itself off, which is a stop.
pub async fn crash_and_poweroff(env: &mut Env, runtime: &InstanceRuntime) -> anyhow::Result<()> {
    let helper = env.helper_pid().context("no helper process")?;
    let started = Instant::now();
    std::process::Command::new("kill")
        .args(["-9", &helper.to_string()])
        .status()?;
    let mut state = runtime.state();
    let failed = tokio::time::timeout(
        Duration::from_secs(10),
        state.wait_for(|state| matches!(state, InstanceState::Failed(_))),
    )
    .await
    .map(|state| state.map(|state| state.clone()));
    let elapsed = started.elapsed();
    let flows = runtime.net().flows().len();
    env.report.check(
        "helper killed: Failed(Crashed), gateway link gone",
        matches!(&failed, Ok(Ok(InstanceState::Failed(failure))) if failure.kind == cm_instance::FailureKind::Crashed)
            && flows == 0,
        format!("{failed:?} after {} ms; flows left {flows}", elapsed.as_millis()),
    );

    let restarted = runtime.ensure_ready().await;
    env.report.check(
        "Failed can be started again",
        restarted.is_ok(),
        format!("{restarted:?}"),
    );
    restarted?;
    let started = Instant::now();
    // The session may end with the connection rather than an exit status.
    let _ = guest::root(runtime, "systemctl --no-block poweroff").await;
    let stopped = tokio::time::timeout(
        Duration::from_secs(30),
        state.wait_for(|state| *state == InstanceState::Stopped(StopCause::GuestPoweredOff)),
    )
    .await
    .is_ok();
    env.report.check(
        "poweroff inside Linux is a stop",
        stopped && env.helper_pid().is_none(),
        format!(
            "Stopped(GuestPoweredOff) after {:.2}s; helper left: {:?}",
            started.elapsed().as_secs_f64(),
            env.helper_pid()
        ),
    );
    Ok(())
}
