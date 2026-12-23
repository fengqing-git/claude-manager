//! Clearing closed conversations' temporary files (`InstanceRuntime::clear_scratch`) in a real
//! Linux: what was touched lately stays, what nobody uses goes, what a program works in stays.
//! A few seconds; the conversations are made up, so it needs no Claude Code.

use std::collections::BTreeMap;
use std::time::{Duration, Instant};

use anyhow::{Context, bail};
use cm_instance::InstanceRuntime;

use crate::env::Env;
use crate::guest;
use crate::timeline::Timeline;

const LEFT: &str = "6f1d2c3b-4a5e-4f60-8172-93a4b5c6d7e8";
const WORKED_IN: &str = "0b9c8d7e-6f5a-4b3c-9d2e-1f0a9b8c7d6e";
const WITHOUT_FILES: &str = "11111111-2222-4333-8444-555555555555";
const FILE_MIB: u64 = 32;

/// A folder for each conversation it is given, as Claude Code names them, with one file; a
/// program goes on working in the last one. `$mib` is the file's size.
const MAKE: &str = r#"set -e
number() { python3 -c 'import hashlib, sys
digest = hashlib.sha256(sys.argv[1].encode()).digest()
print("%012d" % (int.from_bytes(digest[:8], "big") % 10**12))' "$1"; }
for session in "$@"; do
  folder=/tmp/claude-$(id -u)/s/$(number "$session")/scratchpad
  mkdir -p "$folder"
  head -c "${mib}M" /dev/urandom > "$folder/file"
done
cd "$folder"
setsid sleep 60 < /dev/null > /dev/null 2>&1 &
"#;

pub async fn scratch(env: &mut Env, runtime: &InstanceRuntime, _: &Timeline) -> anyhow::Result<()> {
    let make = format!("mib={FILE_MIB}; set -- {LEFT} {WORKED_IN}; {MAKE}");
    let made = guest::sh(runtime, &make).await?;
    if !made.status.is_success() {
        bail!("making the folders failed: {}", made.stderr);
    }
    let sessions = [LEFT, WORKED_IN, WITHOUT_FILES].map(str::to_owned);
    let kept = |all: &[&str], why: &str| {
        let all = all
            .iter()
            .map(|session| ((*session).to_owned(), why.into()));
        all.collect::<BTreeMap<String, String>>()
    };

    let lately = runtime
        .clear_scratch(&sessions, Duration::from_secs(3600))
        .await?;
    env.report.check(
        "scratch: what was touched lately stays",
        lately.cleared.is_empty() && lately.kept == kept(&[LEFT, WORKED_IN], "recent"),
        format!("{lately:?}"),
    );

    let before = used_kib(runtime).await?;
    let started = Instant::now();
    let now = runtime.clear_scratch(&sessions, Duration::ZERO).await?;
    let elapsed = started.elapsed();
    let freed = before.saturating_sub(used_kib(runtime).await?);
    env.report.check(
        "scratch: what nobody uses goes, what a program works in stays",
        now.cleared.keys().eq([LEFT]) && now.kept == kept(&[WORKED_IN], "used"),
        format!("{now:?} in {} ms", elapsed.as_millis()),
    );
    env.report.check(
        "scratch: /tmp, which is memory, holds that much less",
        // Give or take what else is written there meanwhile.
        freed >= (FILE_MIB - 1) << 10,
        format!("{freed} KiB less"),
    );
    let left = guest::sh(runtime, "ls -A /tmp/claude-$(id -u)/s").await?;
    env.report.check(
        "scratch: one folder is left",
        left.stdout.lines().count() == 1,
        left.stdout.trim(),
    );
    Ok(())
}

async fn used_kib(runtime: &InstanceRuntime) -> anyhow::Result<u64> {
    let ran = guest::sh(runtime, "df -k --output=used /tmp | tail -1").await?;
    ran.stdout.trim().parse().context("df")
}
