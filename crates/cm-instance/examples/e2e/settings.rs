//! Account settings applied to a running Linux (time zone, locale) and the
//! exit IP check's classification when the address services fail.

use std::time::Instant;

use anyhow::Context;
use cm_instance::{
    ExitIpError, ExitIpService, ExitIpSource, InstanceRuntime, StopMode, check_exit_ip_with,
};
use url::Url;

use crate::env::Env;
use crate::guest;

/// Time zone, LANG, and when the files holding them last changed (seconds since the epoch).
const SHOW: &str = r#"printf '%s|%s|%s|%s\n' "$(timedatectl show --property=Timezone --value)" "$(locale 2>/dev/null | sed -n 's/^LANG=//p')" "$(stat -c %Y /etc/locale.conf)" "$(stat -c %Y /etc/localtime)""#;

pub async fn environment(env: &mut Env, runtime: &InstanceRuntime) -> anyhow::Result<()> {
    let (timezone, locale) = ("Europe/Berlin", "de_DE.UTF-8");
    let started = Instant::now();
    runtime.set_environment(timezone, locale).await?;
    let applied_in = started.elapsed();
    let live = show(runtime).await?;
    env.report.check(
        "time zone and locale change live",
        live.0 == timezone && live.1 == locale,
        format!(
            "{} ms; timedatectl {:?}, a new session's LANG {:?}",
            applied_in.as_millis(),
            live.0,
            live.1
        ),
    );

    // Unchanged files after a reboot: Linux kept them; nothing had to be redone.
    runtime.stop(StopMode::Graceful).await?;
    runtime.ensure_ready().await?;
    let rebooted = show(runtime).await?;
    env.report.check(
        "time zone and locale survive a reboot",
        rebooted == live,
        format!(
            "after reboot {:?} {:?}; /etc/locale.conf and /etc/localtime untouched: {}",
            rebooted.0,
            rebooted.1,
            rebooted.2 == live.2 && rebooted.3 == live.3
        ),
    );

    let started = Instant::now();
    runtime.set_environment(timezone, locale).await?;
    env.report.note(
        "setting the same values again",
        format!(
            "{} ms, nothing changed inside Linux",
            started.elapsed().as_millis()
        ),
    );
    let refused = runtime.set_environment("Mars/Olympus_Mons", locale).await;
    env.report.check(
        "an unknown time zone is refused by Linux",
        matches!(refused, Err(cm_instance::InstanceError::InvalidTimezone(_))),
        format!("{refused:?}"),
    );
    let host = std::env::var("E2E_TIMEZONE").unwrap_or_else(|_| crate::env::host_timezone());
    runtime.set_environment(&host, "en_US.UTF-8").await?;
    Ok(())
}

async fn show(runtime: &InstanceRuntime) -> anyhow::Result<(String, String, String, String)> {
    let ran = guest::sh(runtime, SHOW).await?;
    let mut fields = ran.stdout.trim().splitn(4, '|').map(str::to_owned);
    let mut next = || fields.next().unwrap_or_default();
    Ok((next(), next(), next(), next()))
}

/// Through the dev proxy, from the Mac: no VM needed.
pub async fn exit_ip_services(env: &mut Env) -> anyhow::Result<()> {
    let proxy = env.socks.proxy();
    let url = |text: &str| Url::parse(text).context("test URL");
    // The trace host answers 404 here; nothing listens on 127.0.0.1:9 (as the proxy sees it).
    let broken_trace = url("https://www.cloudflare.com/cdn-cgi/cm-e2e-missing")?;
    let unreachable = url("https://127.0.0.1:9/")?;

    let third = ExitIpService {
        trace_url: broken_trace.clone(),
        fallback_url: unreachable.clone(),
        ..ExitIpService::default()
    };
    let found = check_exit_ip_with(&proxy, &third).await;
    env.report.check(
        "exit IP: the third provider answers when the others fail",
        matches!(&found, Ok(found) if found.source == ExitIpSource::AmazonCheckIp),
        format!("{found:?}"),
    );

    let none = ExitIpService {
        trace_url: broken_trace,
        fallback_url: unreachable.clone(),
        second_fallback_url: unreachable,
        ..ExitIpService::default()
    };
    let started = Instant::now();
    let failed = check_exit_ip_with(&proxy, &none).await;
    let detail = match &failed {
        Err(error @ ExitIpError::ServiceUnavailable(failures)) => format!("{error}: {failures}"),
        other => format!("{other:?}"),
    };
    env.report.check(
        "exit IP: unreachable address services are not a proxy failure",
        matches!(failed, Err(ExitIpError::ServiceUnavailable(_))),
        format!("{} ms; {detail}", started.elapsed().as_millis()),
    );
    Ok(())
}
