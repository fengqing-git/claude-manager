use std::num::NonZeroUsize;
use std::sync::Arc;
use std::time::Duration;

use lru::LruCache;
use tokio::time::Instant;

use super::message::{Answer, CacheKey};

pub(crate) const CAPACITY: NonZeroUsize = NonZeroUsize::new(4096).expect("non-zero constant");

struct Entry {
    answer: Arc<Answer>,
    stored: Instant,
    expires: Instant,
}

/// Answers by question, served until their TTL runs out.
pub(crate) struct Cache {
    entries: LruCache<CacheKey, Entry>,
}

impl Cache {
    pub(crate) fn new(capacity: NonZeroUsize) -> Self {
        Self {
            entries: LruCache::new(capacity),
        }
    }

    /// The answer and how long ago it was fetched.
    pub(crate) fn get(&mut self, key: &CacheKey, now: Instant) -> Option<(Arc<Answer>, Duration)> {
        let entry = self.entries.get(key)?;
        if now >= entry.expires {
            self.entries.pop(key);
            return None;
        }
        Some((Arc::clone(&entry.answer), now - entry.stored))
    }

    pub(crate) fn insert(&mut self, key: CacheKey, answer: Arc<Answer>, now: Instant) {
        if let Some(ttl) = answer.cache_ttl {
            let entry = Entry {
                answer,
                stored: now,
                expires: now + ttl,
            };
            self.entries.put(key, entry);
        }
    }

    pub(crate) fn clear(&mut self) {
        self.entries.clear();
    }
}

#[cfg(test)]
mod tests {
    use std::net::Ipv4Addr;

    use hickory_proto::op::ResponseCode;
    use hickory_proto::rr::RecordType;

    use super::*;
    use crate::dns::message::{Query, parse_answer, parse_query};
    use crate::dns::testutil::*;

    fn answered(name: &str, ttl: u32) -> (Query, Arc<Answer>) {
        let query = parse_query(&query_wire(1, name, RecordType::A, None)).expect("query");
        let wire = response_wire(
            query.wire(),
            ResponseCode::NoError,
            vec![a_record(name, ttl, Ipv4Addr::new(1, 2, 3, 4))],
            vec![],
        );
        let answer = Arc::new(parse_answer(wire, &query).expect("answer"));
        (query, answer)
    }

    #[test]
    fn serves_until_the_ttl_expires() {
        let mut cache = Cache::new(CAPACITY);
        let start = Instant::now();
        let (query, answer) = answered("example.com.", 30);
        cache.insert(query.key.clone(), answer, start);

        let (_, age) = cache
            .get(&query.key, start + Duration::from_secs(10))
            .expect("fresh");
        assert_eq!(age, Duration::from_secs(10));
        assert!(
            cache
                .get(&query.key, start + Duration::from_secs(30))
                .is_none()
        );
        assert!(
            cache
                .get(&query.key, start + Duration::from_secs(10))
                .is_none(),
            "evicted"
        );
    }

    #[test]
    fn evicts_the_least_recently_used() {
        let mut cache = Cache::new(NonZeroUsize::new(2).expect("non-zero"));
        let now = Instant::now();
        let (a, answer_a) = answered("a.example.", 60);
        let (b, answer_b) = answered("b.example.", 60);
        let (c, answer_c) = answered("c.example.", 60);
        cache.insert(a.key.clone(), answer_a, now);
        cache.insert(b.key.clone(), answer_b, now);
        assert!(cache.get(&a.key, now).is_some());
        cache.insert(c.key.clone(), answer_c, now);
        assert!(cache.get(&b.key, now).is_none());
        assert!(cache.get(&a.key, now).is_some());
    }

    #[test]
    fn uncacheable_answers_are_skipped_and_clear_empties() {
        let mut cache = Cache::new(CAPACITY);
        let now = Instant::now();
        let (zero, answer) = answered("zero.example.", 0);
        cache.insert(zero.key.clone(), answer, now);
        assert!(cache.get(&zero.key, now).is_none());

        let (q, answer) = answered("example.com.", 60);
        cache.insert(q.key.clone(), answer, now);
        cache.clear();
        assert!(cache.get(&q.key, now).is_none());
    }
}
