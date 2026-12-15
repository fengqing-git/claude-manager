//! Which alerts are due: one for each threshold a usage window passes, once until the window
//! resets. What was sent is kept in storage, so that restarting the app repeats nothing.

use std::collections::BTreeMap;

use claude_manager_plugin::clock;
use claude_manager_plugin::storage;
use claude_manager_plugin::types::{Account, QuotaWindow};
use claude_manager_plugin::{ApiError, Result};

pub const THRESHOLDS: [u8; 2] = [80, 95];
const SENT: &str = "sent/";

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Window {
    FiveHour,
    Weekly,
}

impl Window {
    fn key(self) -> &'static str {
        match self {
            Self::FiveHour => "five-hour",
            Self::Weekly => "weekly",
        }
    }
}

pub struct Reading {
    pub account: String,
    pub name: String,
    pub window: Window,
    pub percent: u8,
    /// When the window starts afresh, in milliseconds since 1970, if the reading said.
    pub resets_at: Option<u64>,
    /// The window as the reading names it, so that a new window is told from the old one.
    period: String,
}

impl Reading {
    /// `None` for a window that has reset since it was read.
    pub fn new(account: &Account, window: Window, reading: QuotaWindow, now: u64) -> Option<Self> {
        let resets_at = reading
            .resets_at
            .as_deref()
            .and_then(clock::parse_timestamp);
        if resets_at.is_some_and(|at| at <= now) {
            return None;
        }
        Some(Self {
            account: account.id.clone(),
            name: account.name.clone(),
            window,
            percent: reading.percent,
            resets_at,
            period: reading.resets_at.unwrap_or_else(|| "-".into()),
        })
    }

    fn key(&self) -> String {
        format!("{SENT}{}/{}", self.account, self.window.key())
    }
}

/// The highest threshold already told of, by window.
pub struct Alerts(BTreeMap<String, (String, u8)>);

impl Alerts {
    pub async fn load() -> Result<Self> {
        let mut sent = BTreeMap::new();
        for key in storage::keys(SENT.into()).await? {
            let value = storage::get(key.clone()).await?.unwrap_or_default();
            if let Some((period, threshold)) = value.rsplit_once('|')
                && let Ok(threshold) = threshold.parse()
            {
                sent.insert(key, (period.to_owned(), threshold));
            }
        }
        Ok(Self(sent))
    }

    pub fn due(&self, reading: &Reading) -> Option<u8> {
        let passed = THRESHOLDS
            .into_iter()
            .filter(|&threshold| reading.percent >= threshold)
            .max()?;
        let told = match self.0.get(&reading.key()) {
            Some((period, threshold)) if *period == reading.period => *threshold,
            _ => 0,
        };
        (passed > told).then_some(passed)
    }

    pub async fn mark(&mut self, reading: &Reading, threshold: u8) -> Result<(), ApiError> {
        let key = reading.key();
        storage::set(key.clone(), format!("{}|{threshold}", reading.period)).await?;
        self.0.insert(key, (reading.period.clone(), threshold));
        Ok(())
    }

    /// Forgets the windows of accounts that are gone.
    pub async fn forget_others(&mut self, accounts: &[String]) -> Result<(), ApiError> {
        let gone: Vec<String> = self
            .0
            .keys()
            .filter(|key| {
                !accounts
                    .iter()
                    .any(|account| key.starts_with(&format!("{SENT}{account}/")))
            })
            .cloned()
            .collect();
        for key in gone {
            storage::delete(key.clone()).await?;
            self.0.remove(&key);
        }
        Ok(())
    }
}
