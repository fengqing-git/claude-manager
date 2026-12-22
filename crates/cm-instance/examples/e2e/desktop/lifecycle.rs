//! The app's life around the session: `claude://` links handed to it, a main process a
//! restart left behind, and a keyring made with another password.

use std::time::{Duration, Instant};

use cm_desktop_wire::{Role, ToGuest, ToHost, WindowId};
use cm_instance::InstanceRuntime;

use crate::desktop::checks::note_messages;
use crate::desktop::host::Host;
use crate::env::Env;
use crate::guest;

/// Main processes of the app (Chromium's helpers carry a `--type=`).
const MAIN_PROCESSES: &str = "alive=0; zombies=0; for p in $(pgrep -x claude-desktop); do tr '\\0' ' ' < /proc/$p/cmdline | grep -q -- --type= && continue; if grep -q '^State:.*Z' /proc/$p/status; then zombies=$((zombies + 1)); else alive=$((alive + 1)); fi; done; echo \"$alive $zombies\"";

/// The display program's trace of each toplevel's first map (geometry, surface, asked size).
pub fn note_maps(env: &mut Env, host: &Host, name: &str) {
    let maps: Vec<String> = host
        .traces_since(0)
        .into_iter()
        .filter(|line| line.starts_with("a toplevel maps"))
        .collect();
    env.report.note(name, maps.join("; "));
}

/// Claude Desktop restores the size it saved when it quit: a third launch after the second
/// session quit cleanly must open at the same size, not grow by the window's insets.
pub async fn same_size_again(
    env: &mut Env,
    runtime: &InstanceRuntime,
    secret: &str,
    before: Option<(u32, u32)>,
) -> anyhow::Result<()> {
    let mut host = Host::open(runtime, "hidden", secret, &[]).await?;
    host.send(&ToGuest::Hello {
        version: cm_desktop_wire::VERSION,
        scale: crate::desktop::checks::SCALE,
        output_width: crate::desktop::checks::SCREEN.0,
        output_height: crate::desktop::checks::SCREEN.1,
        dark: false,
        frames_in_flight: cm_desktop_wire::MAX_FRAMES_IN_FLIGHT,
        scale_120: None,
        work_area: None,
        sound: false,
    })
    .await?;
    host.pump_until(Duration::from_secs(120), |host| host.toplevel().is_some())
        .await;
    host.settle(Duration::from_secs(2), Duration::from_secs(30))
        .await;
    let after = host
        .toplevel()
        .and_then(|id| host.windows.get(&id))
        .map(|window| (window.rect.2, window.rect.3));
    note_maps(
        env,
        &host,
        "desktop: the third session's window as it mapped",
    );
    env.report.check(
        "desktop: the app opens at the size it had when it quit (no growth per launch)",
        before.is_some() && before == after,
        format!("second session {before:?}, third session {after:?}"),
    );
    host.eof().await?;
    host.pump_until(Duration::from_secs(20), |host| host.exit.is_some())
        .await;
    Ok(())
}

/// A harmless `claude://` link reaches the running app, which keeps running.
pub async fn open_uri(env: &mut Env, host: &mut Host, id: WindowId) -> anyhow::Result<()> {
    let since = host.messages.len();
    host.send(&ToGuest::OpenUri {
        url: "claude://claude.ai/new".to_owned(),
    })
    .await?;
    host.pump_for(Duration::from_secs(10)).await;
    let exited = host
        .messages_since(since)
        .iter()
        .any(|message| matches!(message, ToHost::Exited { .. }));
    let toplevels = host
        .windows
        .values()
        .filter(|window| window.role == Role::Toplevel && window.title.as_deref() == Some("Claude"))
        .count();
    env.report.check(
        "desktop: a claude:// link is handed to the running app, which keeps its window",
        !exited && host.exit.is_none() && host.windows.contains_key(&id) && toplevels == 1,
        format!(
            "main window {id} still there: {}; Claude windows {toplevels}; exited {exited}",
            host.windows.contains_key(&id)
        ),
    );
    note_messages(
        env,
        host,
        since,
        "desktop: messages after the claude:// link",
    );
    Ok(())
}

/// What each main process of the app waits on, right after a restart: saved to
/// `$CM_HOME/desktop/restart-inspect.txt` to tell why an old one stays.
pub async fn inspect_mains(env: &mut Env, runtime: &InstanceRuntime) -> anyhow::Result<()> {
    let ran = guest::root(
        runtime,
        "d=$(pgrep -x cm-desktop-disp | head -1)
echo \"== display $d threads (name, wait, syscall)\"
for t in /proc/$d/task/*; do echo \"$(cat $t/comm) $(cat $t/wchan) $(cut -d' ' -f1-2 $t/syscall)\"; done | sort | uniq -c
for p in $(pgrep -x claude-desktop); do
  echo \"-- $p state $(awk '/^State/{print $2}' /proc/$p/status) parent $(ps -o ppid= -p $p | tr -d ' ') exit signal $(sed 's/.*) //' /proc/$p/stat | awk '{print $36}')\"
done
for p in $(pgrep -x claude-desktop); do
  tr '\\0' ' ' < /proc/$p/cmdline | grep -q -- --type= && continue
  echo \"== main $p parent $(ps -o ppid= -p $p | tr -d ' ') age $(ps -o etimes= -p $p | tr -d ' ')s state $(awk '/^State/{print $2}' /proc/$p/status) threads $(ls /proc/$p/task | wc -l)\"
  echo \"-- stack\"; head -8 /proc/$p/stack
  echo \"-- threads by name and wait\"; for t in /proc/$p/task/*; do echo \"$(cat $t/comm) $(cat $t/wchan)\"; done | sort | uniq -c | sort -rn | head -25
  echo \"-- descriptors\"; ls -l /proc/$p/fd 2>/dev/null | awk 'NR>1{print $NF}' | sed -e 's/:\\[.*//' -e 's#^/.*#file#' | sort | uniq -c
  echo \"-- children\"; ps -o pid=,etimes=,args= --ppid $p | cut -c1-120
done",
    )
    .await?;
    std::fs::write(env.path("desktop/restart-inspect.txt"), &ran.stdout)?;
    let mains = ran
        .stdout
        .lines()
        .filter(|line| line.starts_with("== main"))
        .count();
    env.report.note(
        "desktop: main processes right after the restart",
        format!(
            "{mains}; details in {}",
            env.path("desktop/restart-inspect.txt").display()
        ),
    );
    Ok(())
}

/// After the app restarted itself, no old main process stays: alive (counted without
/// zombies) or as a zombie nobody collects.
pub async fn left_behind(
    env: &mut Env,
    runtime: &InstanceRuntime,
    host: &mut Host,
) -> anyhow::Result<()> {
    let start = Instant::now();
    let mut count = String::new();
    while start.elapsed() < Duration::from_secs(40) {
        let (ran, ()) = tokio::join!(
            guest::sh(runtime, MAIN_PROCESSES),
            host.pump_for(Duration::from_secs(3))
        );
        count = ran?.stdout.trim().to_owned();
        if count == "1 0" {
            break;
        }
    }
    env.report.check(
        "desktop: the main process a restart left behind is stopped",
        count == "1 0" && host.exit.is_none(),
        format!(
            "main processes alive and zombie: {count} after {:.0} s; session exit {:?}",
            start.elapsed().as_secs_f64(),
            host.exit
        ),
    );
    Ok(())
}

/// Puts a login keyring made with another password in place, as if this computer had lost
/// its copy. The account's own keyring is moved aside first (never deleted) and put back by
/// [`restore_keyring`].
pub async fn plant_foreign_keyring(runtime: &InstanceRuntime) -> anyhow::Result<String> {
    let ran = guest::sh(
        runtime,
        "k=~/.local/share/keyrings
[ -e $k/login.keyring ] && mv $k/login.keyring $k/login.keyring.e2e-saved
dbus-run-session -- sh -c 'printf another-password | gnome-keyring-daemon --unlock --components=secrets >/dev/null; sleep 1; for p in $(pgrep -u $(id -u) -x gnome-keyring-d); do kill $p; done'
ls $k/",
    )
    .await?;
    Ok(ran.stdout.split_whitespace().collect::<Vec<_>>().join(" "))
}

/// Puts the account's own keyring back; the ones the test made stay beside it.
pub async fn restore_keyring(env: &mut Env, runtime: &InstanceRuntime) -> anyhow::Result<()> {
    let ran = guest::sh(
        runtime,
        "k=~/.local/share/keyrings
if [ -e $k/login.keyring.e2e-saved ]; then mv $k/login.keyring $k/login.keyring.e2e-made-$(date +%s); mv $k/login.keyring.e2e-saved $k/login.keyring && echo restored; fi
ls $k/",
    )
    .await?;
    env.report.note(
        "desktop: the account's own keyring",
        ran.stdout.split_whitespace().collect::<Vec<_>>().join(" "),
    );
    Ok(())
}

/// What the keyrings folder holds after a session recovered from a foreign keyring.
pub async fn check_recovered_keyring(
    env: &mut Env,
    runtime: &InstanceRuntime,
    before: &str,
    titles: &[Option<String>],
    stderr: &str,
) -> anyhow::Result<()> {
    let ran = guest::sh(runtime, "ls ~/.local/share/keyrings/").await?;
    let files: Vec<&str> = ran.stdout.split_whitespace().collect();
    let is_moved = files
        .iter()
        .any(|file| file.starts_with("login.keyring.unusable-"))
        && files.contains(&"login.keyring");
    let is_logged = stderr.contains("did not open with this computer's password");
    let has_prompt = titles
        .iter()
        .any(|title| title.as_deref() != Some("Claude"));
    env.report.check(
        "desktop: a keyring made with another password is moved aside, without a prompt",
        is_moved && is_logged && !has_prompt,
        format!("before: [{before}]; after: {files:?}; logged: {is_logged}; windows {titles:?}"),
    );
    Ok(())
}
