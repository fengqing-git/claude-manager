//! What a desktop session costs, and links it opens.

use std::time::Duration;

use cm_desktop_wire::ToHost;
use cm_instance::InstanceRuntime;

use crate::desktop::host::Host;
use crate::env::{Env, cpu_seconds};
use crate::guest;

const IDLE_SECONDS: u64 = 10;

/// CPU while the app sits on its page with frames acknowledged, in Linux and on this Mac.
pub async fn idle(env: &mut Env, runtime: &InstanceRuntime, host: &mut Host) -> anyhow::Result<()> {
    let qemu = env.account_qemu();
    let qemu_before: f64 = qemu.iter().filter_map(|pid| cpu_seconds(*pid)).sum();
    let frames = host.frames;
    let script = format!(
        "display=$(pgrep -x cm-desktop-disp | head -1); head -1 /proc/stat; ps -o time= -p $display; sleep {IDLE_SECONDS}; head -1 /proc/stat; ps -o time= -p $display"
    );
    let (ran, ()) = tokio::join!(
        guest::sh(runtime, &script),
        host.pump_for(Duration::from_secs(IDLE_SECONDS + 2))
    );
    let ran = ran?;
    let qemu_after: f64 = qemu.iter().filter_map(|pid| cpu_seconds(*pid)).sum();
    let stats: Vec<Vec<u64>> = ran
        .stdout
        .lines()
        .filter(|line| line.starts_with("cpu "))
        .map(|line| {
            line.split_whitespace()
                .skip(1)
                .filter_map(|value| value.parse().ok())
                .collect()
        })
        .collect();
    let busy = |values: &Vec<u64>| -> (u64, u64) {
        let total: u64 = values.iter().sum();
        let idle = values.get(3).copied().unwrap_or(0) + values.get(4).copied().unwrap_or(0);
        (total - idle, total)
    };
    let linux = match stats.as_slice() {
        [before, after] => {
            let (busy_before, total_before) = busy(before);
            let (busy_after, total_after) = busy(after);
            let total = total_after.saturating_sub(total_before).max(1);
            format!(
                "{:.1}% of all vCPUs busy",
                busy_after.saturating_sub(busy_before) as f64 * 100.0 / total as f64
            )
        }
        _ => "no /proc/stat reading".to_owned(),
    };
    env.report.note(
        "desktop: idle on the welcome page",
        format!(
            "Linux {linux}; QEMU on this Mac {:.1}% of one core over {IDLE_SECONDS} s; {} frames meanwhile; display CPU time {:?}",
            (qemu_after - qemu_before) * 100.0 / IDLE_SECONDS as f64,
            host.frames - frames,
            ran.stdout
                .lines()
                .filter(|line| !line.starts_with("cpu "))
                .map(str::trim)
                .collect::<Vec<_>>()
        ),
    );
    Ok(())
}

/// `open-url` through the session's socket: web links go to this computer, others do not.
pub async fn open_url(
    env: &mut Env,
    runtime: &InstanceRuntime,
    host: &mut Host,
) -> anyhow::Result<()> {
    let since = host.messages.len();
    let script = "d=$(ls -d /run/user/$(id -u)/cm-desktop.* /tmp/cm-desktop-$(id -u)/cm-desktop.* 2>/dev/null | head -1)
export CM_DESKTOP_SOCKET=$d/open.sock
stat -c %a \"$CM_DESKTOP_SOCKET\"
/usr/local/libexec/cm/cm-desktop-display open-url 'https://example.com/e2e?token=secret'; echo rc=$?
/usr/local/libexec/cm/cm-desktop-display open-url 'file:///etc/passwd'; echo rc=$?
for i in 1 2 3 4 5 6; do /usr/local/libexec/cm/cm-desktop-display open-url \"https://example.com/$i\" 2>/dev/null; echo rc=$?; done";
    let ran = guest::sh(runtime, script).await?;
    host.pump_for(Duration::from_secs(1)).await;
    let urls: Vec<String> = host
        .messages_since(since)
        .iter()
        .filter_map(|message| match message {
            ToHost::OpenUrl { url } => Some(url.clone()),
            _ => None,
        })
        .collect();
    let codes: Vec<&str> = ran
        .stdout
        .lines()
        .filter_map(|line| line.strip_prefix("rc="))
        .collect();
    let mode = ran
        .stdout
        .lines()
        .next()
        .unwrap_or_default()
        .trim()
        .to_owned();
    env.report.check(
        "desktop: open-url passes web links on, refuses others and floods",
        mode == "600"
            && urls.first().map(String::as_str) == Some("https://example.com/e2e?token=secret")
            && codes.first() == Some(&"0")
            && codes.get(1) == Some(&"1")
            && urls.len() == 5
            && codes.last() == Some(&"1"),
        format!(
            "socket mode {mode}, exit codes {codes:?}, {} links arrived",
            urls.len()
        ),
    );
    Ok(())
}

/// `open-url` with files: a shared file opens, a shared folder (given as a `file://` link) is
/// shown in the file manager, anything outside the shared folders is refused.
pub async fn open_paths(
    env: &mut Env,
    runtime: &InstanceRuntime,
    host: &mut Host,
) -> anyhow::Result<()> {
    // Let the link test's rate window pass first.
    host.pump_for(Duration::from_secs(11)).await;
    let files = env.path("desktop/files").canonicalize()?;
    let file = files.join("shared.txt");
    let folder_link = format!("file://{}", files.to_string_lossy().replace(' ', "%20"));
    let since = host.messages.len();
    let script = format!(
        "d=$(ls -d /run/user/$(id -u)/cm-desktop.* /tmp/cm-desktop-$(id -u)/cm-desktop.* 2>/dev/null | head -1)
export CM_DESKTOP_SOCKET=$d/open.sock
/usr/local/libexec/cm/cm-desktop-display open-url {}; echo rc=$?
/usr/local/libexec/cm/cm-desktop-display open-url {}; echo rc=$?
/usr/local/libexec/cm/cm-desktop-display open-url /etc/hostname; echo rc=$?",
        cm_guest::quote(&file.to_string_lossy()),
        cm_guest::quote(&folder_link)
    );
    let ran = guest::sh(runtime, &script).await?;
    host.pump_for(Duration::from_secs(1)).await;
    let opened: Vec<(String, bool)> = host
        .messages_since(since)
        .iter()
        .filter_map(|message| match message {
            ToHost::OpenPath { path, reveal } => Some((path.clone(), *reveal)),
            _ => None,
        })
        .collect();
    let codes: Vec<&str> = ran
        .stdout
        .lines()
        .filter_map(|line| line.strip_prefix("rc="))
        .collect();
    let expected = vec![
        (file.to_string_lossy().into_owned(), false),
        (files.to_string_lossy().into_owned(), true),
    ];
    env.report.check(
        "desktop: open-url opens shared files, shows shared folders, refuses other paths",
        opened == expected && codes == ["0", "0", "1"],
        format!("open_path messages {opened:?}; exit codes {codes:?}"),
    );
    Ok(())
}

/// Memory in Linux with the app open.
pub async fn memory(env: &mut Env, runtime: &InstanceRuntime) -> anyhow::Result<()> {
    let ran = guest::sh(
        runtime,
        "free -m | awk '/Mem:/{print \"used \" $3 \" MiB of \" $2}'
pss() { total=0; n=0; for p in $(pgrep -x \"$1\"); do v=$(awk '/^Pss:/{print $2}' /proc/$p/smaps_rollup 2>/dev/null); [ -n \"$v\" ] && { total=$((total + v)); n=$((n + 1)); }; done; echo \"$2 PSS $((total / 1024)) MiB in $n processes\"; }
pss claude-desktop claude-desktop; pss chrome_crashpad crashpad; pss cm-desktop-disp cm-desktop-display; pss gnome-keyring-d gnome-keyring; pss xdg-desktop-por xdg-desktop-portal",
    )
    .await?;
    env.report.note(
        "desktop: memory in Linux",
        ran.stdout.lines().collect::<Vec<_>>().join("; "),
    );
    Ok(())
}
