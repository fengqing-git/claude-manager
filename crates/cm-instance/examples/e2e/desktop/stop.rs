//! `e2e desktop-stop`: the account stops while Claude Desktop is open, the way the daemon stops
//! it (graceful, forced once its stop budget runs out), with this test still taking frames as
//! the app's windows do. Claude Desktop must have ended by itself before Linux went down: its
//! session exits with 0, and on the next boot its own log shows it finished quitting and the
//! journal shows the whole shutdown.

use std::time::{Duration, Instant};

use cm_desktop_wire::{ToGuest, VERSION};
use cm_instance::{ExitStatus, InstanceRuntime, InstanceState, StopCause, StopMode};

use crate::desktop::checks::{SCALE, SCREEN, finish_failed};
use crate::desktop::host::Host;
use crate::desktop::prepare;
use crate::env::Env;
use crate::{guest, power};

/// The daemon forces a graceful stop that takes longer than this (`Timing::stop_timeout`) plus
/// what the runtime asks for on top while Claude Desktop is open (`extra_stop_time`).
const DAEMON_STOP_TIMEOUT: Duration = Duration::from_secs(15);
/// The journal survives the boot it describes.
const PERSISTENT_JOURNAL: &str = "install -d -m 2755 -g systemd-journal /var/log/journal && systemd-tmpfiles --create --prefix /var/log/journal >/dev/null 2>&1; journalctl --flush";
const LAST_BOOT: &str = "journalctl -b -1 --no-pager -o short-monotonic";
/// Claude Desktop's own log from its last SIGTERM on (its folder depends on how it runs).
const APP_QUIT_LOG: &str = "f=$(ls -t ~/.config/Claude*/logs/main.log 2>/dev/null | head -1); [ -n \"$f\" ] && awk '/received signal .SIGTERM./{n=NR; delete kept} n{kept[NR]=$0} END{for (i=n; i<=NR; i++) if (i in kept) print kept[i]}' \"$f\" | grep -E 'SIGTERM|onQuitCleanup handlers done|readyForQuit|watchdog|maxtimeout' | cut -c1-200";

pub async fn desktop_stop(env: &mut Env, runtime: &InstanceRuntime) -> anyhow::Result<()> {
    prepare::install(env, runtime).await?;
    let secret = prepare::keyring_secret(env)?;
    guest::root(runtime, PERSISTENT_JOURNAL).await?;
    let mut host = Host::open_as_daemon(runtime, &secret).await?;
    host.send(&ToGuest::Hello {
        version: VERSION,
        scale: SCALE,
        output_width: SCREEN.0,
        output_height: SCREEN.1,
        dark: false,
        frames_in_flight: cm_desktop_wire::MAX_FRAMES_IN_FLIGHT,
        scale_120: None,
        work_area: None,
        sound: false,
    })
    .await?;
    host.pump_until(Duration::from_secs(120), |host| host.toplevel().is_some())
        .await;
    if host.toplevel().is_none() {
        finish_failed(env, &host, "desktop stop: the main window shows");
        return Ok(());
    }
    host.settle(Duration::from_secs(3), Duration::from_secs(60))
        .await;

    let budget = DAEMON_STOP_TIMEOUT + runtime.extra_stop_time();
    let started = Instant::now();
    let stopping = async {
        let graceful = runtime.stop(StopMode::Graceful);
        tokio::pin!(graceful);
        tokio::select! {
            result = &mut graceful => (result, false),
            () = tokio::time::sleep(budget) => {
                let (graceful, forced) = tokio::join!(graceful, runtime.stop(StopMode::Force));
                (graceful.and(forced), true)
            }
        }
    };
    let taking_frames = async {
        host.pump_until(budget * 2, |host| host.exit.is_some())
            .await;
        started.elapsed()
    };
    let ((stopped, is_forced), session_ended) = tokio::join!(stopping, taking_frames);
    stopped?;
    let elapsed = started.elapsed();
    let state = runtime.state().borrow().clone();
    env.report.check(
        "desktop stop: Linux powers off gracefully with Claude Desktop open",
        !is_forced
            && state == InstanceState::Stopped(StopCause::Requested)
            && host.exit == Some(ExitStatus::Code(0)),
        format!(
            "{:.2} s of a {:.0} s budget{}, state {state:?}; the session ended after {:.2} s ({:?})",
            elapsed.as_secs_f64(),
            budget.as_secs_f64(),
            if is_forced { ", forced" } else { "" },
            session_ended.as_secs_f64(),
            host.exit
        ),
    );
    let _ = std::fs::write(env.path("desktop/display-stderr-stop.txt"), &host.stderr);

    power::boot(env, runtime, "desktop stop: boot after the stop").await?;
    let quit = guest::sh(runtime, APP_QUIT_LOG).await?;
    env.report.check(
        "desktop stop: Claude Desktop finished its own quit before Linux went down",
        quit.stdout.contains("marking readyForQuit"),
        quit.stdout.trim().replace('\n', " | "),
    );
    let journal = guest::root(runtime, LAST_BOOT).await?;
    let path = env.path("desktop/stop-journal.txt");
    std::fs::write(&path, &journal.stdout)?;
    let shutdown: Vec<&str> = journal
        .stdout
        .lines()
        .skip_while(|line| !line.contains("System is powering down"))
        .collect();
    env.report.check(
        "desktop stop: the journal saw the whole shutdown",
        shutdown.iter().any(|line| line.contains("Journal stopped")),
        format!(
            "{} lines from power-down to the end, first {:?}, last {:?}; {}",
            shutdown.len(),
            shutdown.first(),
            shutdown.last(),
            path.display()
        ),
    );
    Ok(())
}
