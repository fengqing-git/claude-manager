//! 額度提醒 (Quota Alerts): a system notification when an account's Claude Code usage passes 80%,
//! and again 95%, of its 5-hour or weekly limit. An example of the Rust SDK.

mod alerts;
mod text;

use std::time::Duration;

use claude_manager_plugin::prelude::*;
use claude_manager_plugin::types::{AccountQuota, AccountTarget};
use claude_manager_plugin::{ApiError, ErrorCode, accounts, notify, storage};

use alerts::{Alerts, Reading, Window};
use text::Text;

const EVERY: Duration = Duration::from_secs(5 * 60);
/// Set once the plugin has told the person it is on.
const WELCOMED: &str = "welcomed";

#[plugin::start]
async fn start(config: Config) -> Result<()> {
    let text = Text::new(config.language());
    let mut alerts = Alerts::load().await?;
    let mut welcomed = storage::get(WELCOMED.into()).await?.is_some();
    log::info!("{}", text.started());
    while !stopping() {
        match read_usage(&text).await {
            Ok((accounts, readings)) => {
                if !welcomed {
                    welcome(&text, accounts.len(), &readings).await?;
                    welcomed = true;
                }
                alerts.forget_others(&accounts).await?;
                for reading in &readings {
                    if let Some(threshold) = alerts.due(reading) {
                        alert(&text, reading, threshold).await;
                        alerts.mark(reading, threshold).await?;
                    }
                }
            }
            Err(error) => log::warn!("{}", text.failed(&error)),
        }
        clock::sleep(EVERY).await;
    }
    Ok(())
}

/// The ids of the accounts, and every usage window read since it last reset.
async fn read_usage(text: &Text) -> Result<(Vec<String>, Vec<Reading>)> {
    let views = accounts::list().await?;
    let now = clock::now_ms();
    let mut readings = Vec::new();
    for view in &views {
        let account = &view.account;
        let quota = match quota(&account.id).await {
            Ok(quota) => quota,
            Err(error) => {
                log::warn!("{}", text.failed_for(&account.name, &error.into()));
                continue;
            }
        };
        let windows = [
            (Window::FiveHour, quota.five_hour),
            (Window::Weekly, quota.weekly),
        ];
        let mut line = Vec::new();
        for (window, reading) in windows {
            let reading = reading.and_then(|reading| Reading::new(account, window, reading, now));
            line.push(reading.as_ref().map(|reading| reading.percent));
            readings.extend(reading);
        }
        log::debug!("{}", text.usage_line(&account.name, line[0], line[1]));
    }
    Ok((
        views.into_iter().map(|view| view.account.id).collect(),
        readings,
    ))
}

async fn quota(account: &str) -> Result<AccountQuota, ApiError> {
    let mut tries = 0;
    loop {
        match accounts::quota(AccountTarget {
            account: account.to_owned(),
        })
        .await
        {
            Err(error) if error.code == ErrorCode::RateLimited && tries < 3 && !stopping() => {
                tries += 1;
                clock::sleep(error.retry_after().unwrap_or(Duration::from_secs(1))).await;
            }
            answer => return answer,
        }
    }
}

async fn welcome(text: &Text, accounts: usize, readings: &[Reading]) -> Result<()> {
    let highest = readings.iter().max_by_key(|reading| reading.percent);
    let (title, body) = text.welcome(accounts, highest);
    log::info!("{title}: {body}");
    notify::send(title, body).await?;
    storage::set(WELCOMED.into(), clock::timestamp(clock::now_ms())).await?;
    Ok(())
}

async fn alert(text: &Text, reading: &Reading, threshold: u8) {
    let resets_in = reading
        .resets_at
        .map(|at| at.saturating_sub(clock::now_ms()));
    let (title, body) = (
        text.alert_title(reading),
        text.alert_body(threshold, resets_in),
    );
    log::info!("{title}: {body}");
    if let Err(error) = notify::send(title, body).await {
        log::warn!("{}", text.not_sent(&error.into()));
    }
}
