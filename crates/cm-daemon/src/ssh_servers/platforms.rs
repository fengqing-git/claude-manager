//! What each server runs, Unix or Windows, for the `ssh` tools' `servers` listing: learned
//! from every pooled connection and kept in memory per server settings. A listing connects to
//! the servers no connection has told about yet, waiting a few seconds at most.

use std::collections::HashMap;
use std::sync::{Arc, PoisonError};
use std::time::Duration;

use cm_model::SshServerId;
use cm_ssh::Platform;
use cm_store::SshServerRecord;

use super::{SshServers, pool_key, routes};

/// How long a listing waits for the servers it connects to; they keep connecting after.
const DETECT_WAIT: Duration = Duration::from_secs(4);

impl SshServers {
    pub(super) fn remember_platform(&self, server: &SshServerRecord, platform: Platform) {
        self.platforms
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .insert(pool_key(server), platform);
    }

    fn known_platform(&self, server: &SshServerRecord) -> Option<Platform> {
        self.platforms
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .get(&pool_key(server))
            .copied()
    }

    /// The platforms of `listed` that are known, after connecting to the unknown ones whose
    /// host key is trusted.
    pub(super) async fn platforms(
        self: &Arc<Self>,
        listed: &[SshServerRecord],
        servers: &[SshServerRecord],
    ) -> HashMap<SshServerId, Platform> {
        let unknown: Vec<SshServerRecord> = listed
            .iter()
            .filter(|server| {
                self.known_platform(server).is_none() && routes::trusted_key(server).is_ok()
            })
            .cloned()
            .collect();
        if !unknown.is_empty() {
            let servers = Arc::new(servers.to_vec());
            let connecting: Vec<_> = unknown
                .into_iter()
                .map(|server| {
                    let (this, servers) = (Arc::clone(self), Arc::clone(&servers));
                    tokio::spawn(async move {
                        if this.pooled(&server, &servers).await.is_err() {
                            tracing::debug!(server = %server.id, "could not connect to tell a server's platform");
                        }
                    })
                })
                .collect();
            let _ = tokio::time::timeout(DETECT_WAIT, futures::future::join_all(connecting)).await;
        }
        listed
            .iter()
            .filter_map(|server| Some((server.id, self.known_platform(server)?)))
            .collect()
    }
}
