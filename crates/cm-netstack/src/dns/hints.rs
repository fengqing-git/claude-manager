use std::net::Ipv4Addr;
use std::num::NonZeroUsize;
use std::sync::Arc;

use lru::LruCache;

const CAPACITY: NonZeroUsize = NonZeroUsize::new(4096).expect("non-zero constant");

/// The name most recently resolved to each address, to label flows in the UI.
pub(crate) struct HostHints {
    names: LruCache<Ipv4Addr, Arc<str>>,
}

impl HostHints {
    pub(crate) fn new() -> Self {
        Self {
            names: LruCache::new(CAPACITY),
        }
    }

    pub(crate) fn record(&mut self, name: &str, addresses: &[Ipv4Addr]) {
        if addresses.is_empty() {
            return;
        }
        let name: Arc<str> = Arc::from(name);
        for &ip in addresses {
            self.names.put(ip, Arc::clone(&name));
        }
    }

    pub(crate) fn get(&mut self, ip: Ipv4Addr) -> Option<Arc<str>> {
        self.names.get(&ip).cloned()
    }

    pub(crate) fn clear(&mut self) {
        self.names.clear();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn remembers_the_latest_name_per_address() {
        let mut hints = HostHints::new();
        let ip = Ipv4Addr::new(93, 184, 216, 34);
        hints.record("example.com", &[ip]);
        hints.record("www.example.com", &[ip, Ipv4Addr::new(1, 1, 1, 1)]);
        assert_eq!(hints.get(ip).as_deref(), Some("www.example.com"));
        assert_eq!(hints.get(Ipv4Addr::new(8, 8, 8, 8)), None);
    }
}
