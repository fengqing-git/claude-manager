//! End-to-end checks of one account with a real VM (milestone M2).
//!
//! Needs Apple Silicon, the signed helper, the base image in
//! `$CM_HOME/components/linux`, and internet access for the dev SOCKS
//! server (which dials out directly from the Mac — local testing only).
//!
//! ```text
//! export CARGO_TARGET_DIR=$PWD/target/ws-instance CM_HOME=$PWD/target/spike/instance
//! just helper
//! cargo build -p cm-instance --examples
//! $CARGO_TARGET_DIR/debug/examples/e2e <step>
//! ```
//!
//! Steps: `create` (fresh account), `boot`, `provision`, `checks`, `shares`,
//! `sessions`, `environment`, `exit-ip`, `idle`, `wake`, `throughput`, `stop`,
//! or `all` in that order; `lan` checks LAN access, `builds` where builds run, `memory` (about
//! 14 minutes) the memory Linux gives back, `charge` (about 3 minutes) that guest memory QEMU
//! touched counts once, `footprint` (about 35 minutes) what an account costs the Mac, `periodic`
//! (about 13 minutes) what the daemon's periodic work in Linux costs it, `usage` (about half a
//! minute) the readings behind the usage meters, `scratch` (a few seconds) clearing temporary
//! files nobody goes on with and `export` (a few minutes, on a fresh account)
//! the Linux disk export after a forced and after a clean stop, and `claude-version` (a fresh
//! account, the time of two Claude Code installs) the release an account is held to, each on its
//! own. `engines` (after `provision`, with made-up identities) Claude Code's two places.
//! `E2E_SOCKS_ARGS` passes test-only shaping to the dev proxy (e.g. `--stall-once
//! downloads.claude.ai`, `--bandwidth 2000000`).
//! Results go to stdout and `$CM_HOME/e2e-report.txt`; guest logs to
//! `$CM_HOME/e2e-logs.txt`. Every VM is stopped before the program exits.

// Development tooling that runs on its own, outside the daemon: its children are its own.
#![allow(clippy::disallowed_methods)]

mod builds;
mod charge;
mod claude_version;
mod desktop;
mod desktop_install;
mod engines;
mod env;
mod export;
mod footprint;
mod guest;
mod install;
mod lan;
mod memory;
mod network;
mod periodic;
mod power;
mod report;
mod scratch;
mod sessions;
mod settings;
mod sharing;
mod socks;
mod timeline;
mod usage;

use anyhow::bail;

use cm_instance::InstanceRuntime;

use crate::env::Env;
use crate::timeline::Timeline;

#[tokio::main]
async fn main() -> anyhow::Result<()> {
    tracing_subscriber::fmt()
        .with_env_filter(
            tracing_subscriber::EnvFilter::try_from_default_env()
                .unwrap_or_else(|_| "warn,cm_instance=info".into()),
        )
        .with_writer(std::io::stderr)
        .init();
    let step = std::env::args().nth(1).unwrap_or_default();
    let mut env = Env::new(&format!("e2e {step}")).await?;
    let outcome = run(&mut env, &step).await;
    if let Err(error) = &outcome {
        env.report
            .check(&format!("step {step}"), false, format!("{error:#}"));
    }
    env.socks.stop().await?;
    let is_clean = env.report.finish();
    outcome?;
    if !is_clean {
        std::process::exit(1);
    }
    Ok(())
}

async fn run(env: &mut Env, step: &str) -> anyhow::Result<()> {
    match step {
        "create" => power::create(env).await,
        "boot" => with_vm(env, async |_, _, _| Ok(())).await,
        "provision" => with_vm(env, power::provision).await,
        "checks" => with_vm(env, checks).await,
        "shares" => with_vm(env, shares).await,
        "sessions" => with_vm(env, sessions).await,
        "wake" => with_vm(env, wake).await,
        "environment" => with_vm(env, environment).await,
        "exit-ip" => settings::exit_ip_services(env).await,
        "throughput" => with_vm(env, throughput).await,
        "flow" => with_vm(env, flow).await,
        "lan" => with_vm(env, async |env, runtime, _| lan::lan(env, runtime).await).await,
        "builds" => {
            with_vm(env, async |env, runtime, _| {
                builds::builds(env, runtime).await
            })
            .await
        }
        "memory" => with_vm(env, memory::memory).await,
        "charge" => with_vm(env, charge::charge).await,
        "footprint" => with_vm(env, footprint::footprint).await,
        "periodic" => with_vm(env, periodic::periodic).await,
        "usage" => with_vm(env, usage::usage).await,
        "scratch" => with_vm(env, scratch::scratch).await,
        "engines" => with_vm(env, engines::engines).await,
        "export" => export::export(env).await,
        "claude-version" => claude_version::claude_version(env).await,
        "idle" => power::idle(env).await,
        "stop" => {
            with_vm(env, async |env, runtime, _| {
                power::stop(env, runtime).await?;
                power::second_boot(env, runtime).await?;
                power::crash_and_poweroff(env, runtime).await
            })
            .await?;
            power::drop_runtime(env).await
        }
        "run" => {
            let script = std::env::args().nth(2).unwrap_or_default();
            with_vm(env, async move |_, runtime, _| {
                let ran = guest::sh(runtime, &script).await?;
                println!("{}{}{:?}", ran.stdout, ran.stderr, ran.status);
                Ok(())
            })
            .await
        }
        "desktop" => {
            with_vm(env, async |env, runtime, _| {
                desktop::desktop(env, runtime).await
            })
            .await
        }
        "desktop-chooser" => {
            with_vm(env, async |env, runtime, _| {
                desktop::chooser(env, runtime).await
            })
            .await
        }
        "desktop-reveal" => {
            with_vm(env, async |env, runtime, _| {
                desktop::desktop_reveal(env, runtime).await
            })
            .await
        }
        "desktop-appearance" => {
            with_vm(env, async |env, runtime, _| {
                desktop::appearance(env, runtime).await
            })
            .await
        }
        "desktop-stop" => {
            with_vm(env, async |env, runtime, _| {
                desktop::desktop_stop(env, runtime).await
            })
            .await
        }
        "desktop-perf" => {
            with_vm(env, async |env, runtime, _| {
                desktop::perf(env, runtime).await
            })
            .await
        }
        "desktop-scale" => {
            with_vm(env, async |env, runtime, _| {
                desktop::scale(env, runtime).await
            })
            .await
        }
        "desktop-serve" => {
            with_vm(env, async |env, runtime, _| {
                desktop::serve(env, runtime).await
            })
            .await
        }
        "desktop-install" => with_vm(env, desktop_install::install).await,
        "desktop-sh" => {
            let script = std::env::args().nth(2).unwrap_or_default();
            with_vm(env, async move |env, runtime, _| {
                desktop::long_sh(env, runtime, &script).await
            })
            .await
        }
        "all" => all(env).await,
        _ => bail!(
            "usage: e2e <create|boot|provision|checks|shares|sessions|environment|exit-ip|idle|wake|throughput|flow|lan|builds|memory|charge|footprint|periodic|usage|export|claude-version|stop|all|run SCRIPT|desktop|desktop-chooser|desktop-reveal|desktop-appearance|desktop-stop|desktop-perf|desktop-scale|desktop-serve|desktop-sh SCRIPT>"
        ),
    }
}

async fn all(env: &mut Env) -> anyhow::Result<()> {
    power::create(env).await?;
    with_vm(env, async |env, runtime, timeline| {
        power::provision(env, runtime, timeline).await?;
        checks(env, runtime, timeline).await?;
        shares(env, runtime, timeline).await?;
        sessions(env, runtime, timeline).await?;
        environment(env, runtime, timeline).await?;
        wake(env, runtime, timeline).await?;
        throughput(env, runtime, timeline).await?;
        power::stop(env, runtime).await?;
        power::second_boot(env, runtime).await?;
        power::crash_and_poweroff(env, runtime).await
    })
    .await?;
    settings::exit_ip_services(env).await?;
    power::idle(env).await?;
    power::drop_runtime(env).await
}

/// Boots, runs `step`, and always stops again, whatever happened.
async fn with_vm<F>(env: &mut Env, step: F) -> anyhow::Result<()>
where
    F: for<'a> AsyncFnOnce(&'a mut Env, &'a InstanceRuntime, &'a Timeline) -> anyhow::Result<()>,
{
    let runtime = env.runtime(0);
    let result = match power::boot(env, &runtime, "boot").await {
        Ok(timeline) => step(env, &runtime, &timeline).await,
        Err(error) => Err(error),
    };
    if runtime.state().borrow().is_ready() {
        power::stop(env, &runtime).await?;
    } else {
        runtime.stop(cm_instance::StopMode::Graceful).await?;
    }
    result
}

async fn checks(env: &mut Env, runtime: &InstanceRuntime, _: &Timeline) -> anyhow::Result<()> {
    wait_provisioned(runtime).await?;
    network::exit_ip(env, runtime).await?;
    network::leaks(env, runtime).await?;
    network::fail_closed(env, runtime).await
}

async fn shares(env: &mut Env, runtime: &InstanceRuntime, _: &Timeline) -> anyhow::Result<()> {
    sharing::projects(env, runtime).await?;
    sharing::sessions(env, runtime).await
}

async fn sessions(env: &mut Env, runtime: &InstanceRuntime, _: &Timeline) -> anyhow::Result<()> {
    sessions::behaviour(env, runtime).await?;
    sessions::bulk_echo(env, runtime).await?;
    sessions::unread_session(env, runtime).await?;
    sessions::claude_login(env, runtime).await
}

async fn flow(env: &mut Env, runtime: &InstanceRuntime, _: &Timeline) -> anyhow::Result<()> {
    sessions::bulk_echo(env, runtime).await?;
    sessions::unread_session(env, runtime).await
}

async fn environment(env: &mut Env, runtime: &InstanceRuntime, _: &Timeline) -> anyhow::Result<()> {
    settings::environment(env, runtime).await
}

async fn wake(env: &mut Env, runtime: &InstanceRuntime, _: &Timeline) -> anyhow::Result<()> {
    power::wake(env, runtime).await
}

async fn throughput(env: &mut Env, runtime: &InstanceRuntime, _: &Timeline) -> anyhow::Result<()> {
    network::throughput(env, runtime).await
}

/// Leak checks install test tools with apt, which must not race provisioning.
async fn wait_provisioned(runtime: &InstanceRuntime) -> anyhow::Result<()> {
    let mut state = runtime.state();
    state
        .wait_for(|state| {
            !matches!(
                state,
                cm_instance::InstanceState::Ready {
                    provisioning: cm_instance::Provisioning::Pending
                        | cm_instance::Provisioning::Running(_)
                }
            )
        })
        .await?;
    Ok(())
}
