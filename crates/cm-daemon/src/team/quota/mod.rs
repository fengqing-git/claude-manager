//! The usage quota of the accounts that take tasks (`docs/delegation.md`〈額度與自動調度〉):
//! readings from their runs' `rate_limit_event` lines, from the message a run ends with when
//! a limit is reached, and from `/usage` while they have no run ([`probe`]). Kept in memory
//! for the scheduler and in the database across restarts; the app hears `team.quota`.

pub(super) mod book;
mod probe;
pub(super) mod readings;
mod session;

use std::collections::BTreeSet;
use std::sync::PoisonError;

use cm_model::InstanceId;
use cm_proto::{Event, TeamAccountQuota, TeamQuotaWindow};
use cm_store::TeamQuotaRecord;
use jiff::Timestamp;

pub(super) use self::book::{QuotaBook, Reading, Standing};
use self::book::{unnamed_kind, window_of};
pub(super) use self::probe::{Probes, usage_command};
pub(crate) use self::session::{SessionLimit, UsageWindow};
use super::Team;

impl Team {
    /// Takes the readings the database kept, as the daemon starts.
    pub(crate) async fn load_quota(&self) {
        let Ok(records) = self.store.call(|store| store.team_quota()).await else {
            tracing::warn!("could not read the accounts' usage readings");
            return;
        };
        let mut book = self.quota.lock().unwrap_or_else(PoisonError::into_inner);
        for record in records {
            book.observe(
                record.instance,
                &record.kind,
                Reading {
                    used_percent: record.used_percent,
                    resets_at: record.resets_at,
                    is_limited: record.is_limited,
                    observed_at: record.observed_at,
                },
            );
        }
    }

    /// What `account`'s usage means now.
    pub(super) fn standing(&self, account: InstanceId) -> Standing {
        self.quota
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .standing(account, Timestamp::now())
    }

    /// Takes what `account`'s Claude Code said about its usage: kept, told, and a scheduling
    /// pass when it changes whether the account takes tasks.
    pub(super) async fn observe_quota(
        &self,
        account: InstanceId,
        readings: Vec<(String, Reading)>,
    ) {
        if readings.is_empty() {
            return;
        }
        let now = Timestamp::now();
        let (kept, before, after) = {
            let mut book = self.quota.lock().unwrap_or_else(PoisonError::into_inner);
            let before = book.standing(account, now);
            let kept: Vec<(String, Reading)> = readings
                .into_iter()
                .filter(|(kind, reading)| book.observe(account, kind, *reading))
                .collect();
            (kept, before, book.standing(account, now))
        };
        if kept.is_empty() {
            return;
        }
        self.save_readings(account, kept).await;
        self.publish_quota().await;
        if before.state() != after.state() || before.limited != after.limited {
            tracing::info!(
                %account,
                state = ?after.state(),
                window = ?after.limited.map(|(window, _)| window),
                "an account's usage changed whether it takes tasks"
            );
            self.publish_rests().await;
            self.kick();
        }
    }

    /// Has `account` try now despite a limit its readings say it is at, or close to: they read
    /// as not yet read until its Claude Code says again. Whether any reading changed; the
    /// caller tells who rests and runs a pass.
    pub(super) async fn lift_limit(&self, account: InstanceId) -> bool {
        let lifted = self
            .quota
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .lift(account, Timestamp::now());
        if lifted.is_empty() {
            return false;
        }
        self.save_readings(account, lifted).await;
        self.publish_quota().await;
        true
    }

    async fn save_readings(&self, account: InstanceId, readings: Vec<(String, Reading)>) {
        let records: Vec<TeamQuotaRecord> = readings
            .into_iter()
            .map(|(kind, reading)| TeamQuotaRecord {
                instance: account,
                kind,
                used_percent: reading.used_percent,
                resets_at: reading.resets_at,
                is_limited: reading.is_limited,
                observed_at: reading.observed_at,
            })
            .collect();
        let saved = self
            .store
            .call(move |store| {
                for record in &records {
                    store.save_team_quota(record)?;
                }
                Ok(())
            })
            .await;
        if saved.is_err() {
            tracing::warn!(%account, "could not keep an account's usage reading");
        }
    }

    /// `account` ended a run on a limit until `until`, of `window` when its message named one.
    /// A rejection its run reported already (with the exact reset) stands; otherwise the
    /// message's word is kept. The window and reset that hold.
    pub(super) async fn limit_reached(
        &self,
        account: InstanceId,
        window: Option<TeamQuotaWindow>,
        until: Timestamp,
    ) -> (TeamQuotaWindow, Timestamp) {
        let now = Timestamp::now();
        if let Some(limited) = self.standing(account).limited {
            return limited;
        }
        let kind = match window {
            Some(TeamQuotaWindow::FiveHour) => "five_hour",
            Some(TeamQuotaWindow::Weekly) => "seven_day",
            None => unnamed_kind(until, now),
        };
        self.observe_quota(
            account,
            vec![(
                kind.to_owned(),
                Reading {
                    used_percent: Some(100),
                    resets_at: Some(until),
                    is_limited: true,
                    observed_at: now,
                },
            )],
        )
        .await;
        (window_of(kind).unwrap_or(TeamQuotaWindow::FiveHour), until)
    }

    /// The usage of every account some main account lists, by name.
    pub(in crate::team) async fn account_quotas(&self) -> Vec<TeamAccountQuota> {
        let read = self
            .store
            .call(|store| {
                let instances = store.list_instances()?;
                let mut listed = BTreeSet::new();
                for instance in &instances {
                    listed.extend(store.team_settings(instance.id)?.helpers);
                }
                Ok((instances, listed))
            })
            .await;
        let Ok((instances, listed)) = read else {
            tracing::warn!("could not read the accounts for their usage");
            return Vec::new();
        };
        let now = Timestamp::now();
        let book = self.quota.lock().unwrap_or_else(PoisonError::into_inner);
        let mut quotas: Vec<TeamAccountQuota> = instances
            .iter()
            .filter(|instance| listed.contains(&instance.id))
            .map(|instance| {
                quota_of(
                    instance.id,
                    instance.name.as_str(),
                    &book.standing(instance.id, now),
                )
            })
            .collect();
        quotas.sort_by(|first, second| first.name.cmp(&second.name));
        quotas
    }

    pub(super) async fn publish_quota(&self) {
        let quotas = self.account_quotas().await;
        self.events.publish(Event::TeamQuota(quotas));
    }

    /// An account was deleted: its readings went with it in the database.
    pub(crate) fn forget_quota(&self, account: InstanceId) {
        self.quota
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .forget(account);
    }
}

fn quota_of(helper: InstanceId, name: &str, standing: &Standing) -> TeamAccountQuota {
    let (window, until) = match (standing.limited, standing.nearly_full) {
        (Some((window, until)), _) => (Some(window), Some(until)),
        (None, Some((window, resets_at))) => (Some(window), resets_at),
        (None, None) => (None, None),
    };
    TeamAccountQuota {
        helper,
        name: name.to_owned(),
        windows: standing.windows.clone(),
        state: standing.state(),
        window,
        until,
    }
}
