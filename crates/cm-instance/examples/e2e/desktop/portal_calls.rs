//! File chooser portal calls made inside Linux with `gdbus`, on the session's own bus: in the
//! background, so this test can play the app's windows while a call waits, and timed there.

use std::time::{Duration, Instant};

use anyhow::{Context, bail};
use cm_instance::InstanceRuntime;

use crate::guest;

/// Where the background calls leave their answers inside Linux.
const CALLS: &str = "/tmp/cm-chooser-e2e";
const IMPL_NAME: &str = "org.freedesktop.impl.portal.desktop.claudemanager";
const PORTAL_PATH: &str = "/org/freedesktop/portal/desktop";

/// The session bus of the running display program.
pub struct Bus {
    export: String,
}

/// A finished background call: what `gdbus` printed and how long it took, in Linux.
#[derive(Debug)]
pub struct Answer {
    pub output: String,
    pub millis: u64,
}

impl Answer {
    /// The portal's response code, as `gdbus` prints it: `(uint32 1, {})`.
    pub fn response(&self) -> Option<u32> {
        self.output
            .trim()
            .strip_prefix("(uint32 ")?
            .split(',')
            .next()?
            .parse()
            .ok()
    }
}

impl Bus {
    /// Reads `DBUS_SESSION_BUS_ADDRESS` from the display program's environment.
    pub async fn find(runtime: &InstanceRuntime) -> anyhow::Result<Self> {
        let ran = guest::sh(
            runtime,
            "pid=$(pgrep -o -x cm-desktop-disp) && tr '\\0' '\\n' < /proc/$pid/environ | sed -n 's/^DBUS_SESSION_BUS_ADDRESS=//p'",
        )
        .await?;
        let address = ran.stdout.trim();
        if address.is_empty() {
            bail!("no session bus address: {}", ran.stderr.trim());
        }
        Ok(Self {
            export: format!(
                "export DBUS_SESSION_BUS_ADDRESS={}",
                cm_guest::quote(address)
            ),
        })
    }

    /// A call through the portal frontend, as an app makes it; returns at once with the
    /// request's handle.
    pub async fn frontend_open(
        &self,
        runtime: &InstanceRuntime,
        options: &str,
    ) -> anyhow::Result<String> {
        let script = format!(
            "{}\ngdbus call --session --timeout 20 --dest org.freedesktop.portal.Desktop --object-path {PORTAL_PATH} --method org.freedesktop.portal.FileChooser.OpenFile '' 'Pick' {}",
            self.export,
            cm_guest::quote(options)
        );
        let ran = guest::sh(runtime, &script).await?;
        Ok(format!("{}{}", ran.stdout.trim(), ran.stderr.trim()))
    }

    /// Calls the display program's portal backend directly in the background, as
    /// xdg-desktop-portal does, with `handle` as the request; `name` collects the answer.
    pub async fn start(
        &self,
        runtime: &InstanceRuntime,
        name: &str,
        method: &str,
        handle: &str,
        title: &str,
        options: &str,
    ) -> anyhow::Result<()> {
        let call = format!(
            "gdbus call --session --timeout 120 --dest {IMPL_NAME} --object-path {PORTAL_PATH} --method org.freedesktop.impl.portal.FileChooser.{method} {handle} e2e '' {} {}",
            cm_guest::quote(title),
            cm_guest::quote(options)
        );
        let inner = format!(
            "{}\ns=$(date +%s%N)\n{call} > {CALLS}/{name}.out 2>&1\ne=$(date +%s%N)\necho $(((e - s) / 1000000)) > {CALLS}/{name}.ms\n",
            self.export
        );
        let script = format!(
            "mkdir -p {CALLS} && rm -f {CALLS}/{name}.*\ncat > {CALLS}/{name}.sh <<'CM_E2E_END'\n{inner}CM_E2E_END\nsetsid sh {CALLS}/{name}.sh </dev/null >/dev/null 2>&1 &\n"
        );
        let ran = guest::sh(runtime, &script).await?;
        if !ran.stderr.trim().is_empty() {
            bail!("starting the call failed: {}", ran.stderr.trim());
        }
        Ok(())
    }

    /// Waits for the background call `name` to finish, at most `limit`.
    pub async fn answer(
        &self,
        runtime: &InstanceRuntime,
        name: &str,
        limit: Duration,
    ) -> anyhow::Result<Answer> {
        let deadline = Instant::now() + limit;
        loop {
            let ran = guest::sh(
                runtime,
                &format!("cat {CALLS}/{name}.ms 2>/dev/null && cat {CALLS}/{name}.out"),
            )
            .await?;
            if let Some((millis, output)) = ran.stdout.split_once('\n')
                && let Ok(millis) = millis.trim().parse()
            {
                return Ok(Answer {
                    output: output.trim().to_owned(),
                    millis,
                });
            }
            if Instant::now() >= deadline {
                bail!("the call {name} did not finish");
            }
            tokio::time::sleep(Duration::from_millis(200)).await;
        }
    }

    /// `org.freedesktop.impl.portal.Request.Close` on the backend's request object, as
    /// xdg-desktop-portal sends it when the app withdraws a request.
    pub async fn close(&self, runtime: &InstanceRuntime, handle: &str) -> anyhow::Result<String> {
        let ran = guest::sh(
            runtime,
            &format!(
                "{}\ngdbus call --session --timeout 20 --dest {IMPL_NAME} --object-path {handle} --method org.freedesktop.impl.portal.Request.Close",
                self.export
            ),
        )
        .await
        .context("closing the request")?;
        Ok(format!("{}{}", ran.stdout.trim(), ran.stderr.trim()))
    }
}
