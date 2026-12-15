//! How often a plugin may call: for each kind of call, at most so many in any stretch of time
//! of a given length; for the calls that act on an account, that many for each account.

use std::collections::{HashMap, VecDeque};
use std::time::Duration;

use cm_model::InstanceId;
use cm_proto::plugin_api::RateGroup;
use tokio::time::Instant;

use super::grant::Tier;

const SECOND: Duration = Duration::from_secs(1);
const MINUTE: Duration = Duration::from_secs(60);
const HOUR: Duration = Duration::from_secs(3600);

/// What a call counts against.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub(crate) enum Bucket {
    Method(RateGroup),
    Http,
    Storage,
    Notify,
    UiOpen,
    UiMessage,
}

impl Bucket {
    /// How many calls in what time, for a regular plugin.
    fn limits(self) -> &'static [(u32, Duration)] {
        match self {
            Self::Method(RateGroup::ChatSend) => &[(6, MINUTE), (120, HOUR)],
            Self::Method(RateGroup::AccountsControl) => &[(4, MINUTE)],
            Self::Method(RateGroup::Write) => &[(60, MINUTE)],
            Self::Method(RateGroup::Read) => &[(20, SECOND)],
            Self::Http => &[(120, MINUTE)],
            Self::Storage => &[(50, SECOND)],
            Self::Notify => &[(10, MINUTE)],
            Self::UiOpen => &[(6, MINUTE)],
            Self::UiMessage => &[(30, SECOND)],
        }
    }

    fn per_account(self) -> bool {
        matches!(
            self,
            Self::Method(RateGroup::ChatSend | RateGroup::AccountsControl)
        )
    }
}

/// One plugin's counts.
#[derive(Debug)]
pub(crate) struct Limiter {
    factor: Option<u32>,
    /// When the calls still counted were made, oldest first, by bucket, account and limit.
    calls: HashMap<(Bucket, Option<InstanceId>, usize), VecDeque<Instant>>,
}

impl Limiter {
    pub(crate) fn new(tier: Tier) -> Self {
        Self {
            factor: tier.factor(),
            calls: HashMap::new(),
        }
    }

    /// Counts one call at `now`; `Err` with how many milliseconds until one fits. A refused
    /// call counts for nothing.
    pub(crate) fn take(
        &mut self,
        bucket: Bucket,
        account: Option<InstanceId>,
        now: Instant,
    ) -> Result<(), u64> {
        self.take_many(bucket, account, 1, now)
            .map_err(|wait| wait.unwrap_or(u64::MAX))
    }

    /// Counts `many` calls at once, as one call that does as much as they would; `Err` with how
    /// many milliseconds until they fit, or `None` when so many never do. Refused, they count
    /// for nothing.
    pub(crate) fn take_many(
        &mut self,
        bucket: Bucket,
        account: Option<InstanceId>,
        many: usize,
        now: Instant,
    ) -> Result<(), Option<u64>> {
        let Some(factor) = self.factor else {
            return Ok(());
        };
        let account = if bucket.per_account() { account } else { None };
        let mut wait = Duration::ZERO;
        for (index, (count, period)) in bucket.limits().iter().enumerate() {
            let count = count.saturating_mul(factor) as usize;
            if many > count {
                return Err(None);
            }
            let calls = self.calls.entry((bucket, account, index)).or_default();
            while calls
                .front()
                .is_some_and(|made| now.saturating_duration_since(*made) >= *period)
            {
                calls.pop_front();
            }
            // The call that has to go first for these to fit.
            let over = (calls.len() + many).saturating_sub(count);
            if over > 0
                && let Some(made) = calls.get(over - 1)
            {
                wait = wait.max((*made + *period).saturating_duration_since(now));
            }
        }
        if !wait.is_zero() {
            let millis = u64::try_from(wait.as_millis()).unwrap_or(u64::MAX);
            return Err(Some(millis.max(1)));
        }
        for index in 0..bucket.limits().len() {
            let calls = self.calls.entry((bucket, account, index)).or_default();
            calls.extend(std::iter::repeat_n(now, many));
        }
        Ok(())
    }

    /// The most calls of `bucket` that fit in its shortest stretch; `None`: as many as come.
    pub(crate) fn most(&self, bucket: Bucket) -> Option<usize> {
        let factor = self.factor?;
        bucket
            .limits()
            .iter()
            .map(|(count, _)| count.saturating_mul(factor) as usize)
            .min()
    }
}

#[cfg(test)]
mod tests {
    use pretty_assertions::assert_eq;

    use super::*;

    fn account(n: u128) -> Option<InstanceId> {
        Some(InstanceId::from(uuid::Uuid::from_u128(n)))
    }

    #[test]
    fn a_kind_of_call_allows_its_count_in_any_stretch() {
        let mut limiter = Limiter::new(Tier::Regular);
        let start = Instant::now();
        let read = Bucket::Method(RateGroup::Read);
        for _ in 0..20 {
            assert_eq!(limiter.take(read, None, start), Ok(()));
        }
        assert_eq!(limiter.take(read, None, start), Err(1000));
        let later = start + Duration::from_millis(400);
        assert_eq!(limiter.take(read, None, later), Err(600));
        assert_eq!(limiter.take(read, None, start + SECOND), Ok(()));
    }

    #[test]
    fn many_at_once_count_as_many_and_never_more_than_fit() {
        let mut limiter = Limiter::new(Tier::Regular);
        let start = Instant::now();
        let send = Bucket::Method(RateGroup::ChatSend);
        assert_eq!(limiter.take_many(send, None, 4, start), Ok(()));
        assert_eq!(limiter.take_many(send, None, 3, start), Err(Some(60_000)));
        assert_eq!(limiter.take_many(send, None, 2, start), Ok(()));
        assert_eq!(limiter.take(send, None, start), Err(60_000));
        assert_eq!(limiter.take_many(send, None, 7, start), Err(None));
        assert_eq!(limiter.most(send), Some(6));
        assert_eq!(Limiter::new(Tier::Partner).most(send), Some(12));
        assert_eq!(Limiter::new(Tier::Official).most(send), None);
    }

    #[test]
    fn chat_counts_for_each_account_by_the_minute_and_by_the_hour() {
        let mut limiter = Limiter::new(Tier::Regular);
        let start = Instant::now();
        let send = Bucket::Method(RateGroup::ChatSend);
        for _ in 0..6 {
            assert_eq!(limiter.take(send, account(1), start), Ok(()));
        }
        assert!(limiter.take(send, account(1), start).is_err());
        assert_eq!(limiter.take(send, account(2), start), Ok(()));
        let mut sent = 6;
        let mut now = start;
        for _ in 0..359 {
            now += Duration::from_secs(10);
            if limiter.take(send, account(1), now).is_ok() {
                sent += 1;
            }
        }
        assert_eq!(sent, 120);
        assert!(
            limiter
                .take(send, account(1), start + HOUR - SECOND)
                .is_err()
        );
        assert_eq!(limiter.take(send, account(1), start + HOUR), Ok(()));
    }

    #[test]
    fn partners_get_twice_and_official_plugins_no_limit() {
        let start = Instant::now();
        let mut partner = Limiter::new(Tier::Partner);
        let mut official = Limiter::new(Tier::Official);
        for _ in 0..240 {
            assert_eq!(partner.take(Bucket::Http, None, start), Ok(()));
        }
        assert!(partner.take(Bucket::Http, None, start).is_err());
        for _ in 0..10_000 {
            assert_eq!(official.take(Bucket::Http, None, start), Ok(()));
        }
    }

    #[test]
    fn a_refused_call_counts_for_nothing() {
        let mut limiter = Limiter::new(Tier::Regular);
        let start = Instant::now();
        let control = Bucket::Method(RateGroup::AccountsControl);
        for _ in 0..4 {
            limiter.take(control, account(1), start).unwrap();
        }
        for second in 0..59 {
            let now = start + Duration::from_secs(second);
            assert!(limiter.take(control, account(1), now).is_err());
        }
        assert_eq!(limiter.take(control, account(1), start + MINUTE), Ok(()));
    }
}
