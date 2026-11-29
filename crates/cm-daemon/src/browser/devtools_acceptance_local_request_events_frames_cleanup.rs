use std::collections::BTreeSet;
use std::time::Duration;

use super::super::Matcher;
use super::{Frames, Result};
use crate::browser::devtools::Connection;

impl Frames {
    async fn cleanup_phase(
        &mut self,
        connection: &mut Connection,
        matcher: &mut Matcher,
        children: &[String],
        method: &'static str,
    ) -> Result<()> {
        let mut expected = BTreeSet::new();
        let mut errors = Vec::new();
        for child in children {
            let command = self.command(child, method)?;
            expected.insert(command["id"].as_u64().unwrap());
            if connection.send(&command).await.is_err() {
                errors.push("cleanup command send failed");
            }
        }
        let drained = tokio::time::timeout(Duration::from_secs(4), async {
            let mut packets = 0;
            while !expected.is_empty() {
                packets += 1;
                if packets > 128 {
                    errors.push("cleanup packet limit exceeded");
                    break;
                }
                let Some(packet) = connection.output.recv().await else {
                    errors.push("cleanup connection ended");
                    break;
                };
                if let Some(id) = packet.message["id"].as_u64() {
                    expected.remove(&id);
                }
                if self.feed(&packet.message).is_err() {
                    errors.push("cleanup reply or frame observation failed");
                }
                if packet.message["sessionId"]
                    .as_str()
                    .is_some_and(|id| self.owns(id))
                    && matcher.feed(&packet.message).is_err()
                {
                    errors.push("a denied request changed during cleanup");
                }
            }
        })
        .await;
        if drained.is_err() || !expected.is_empty() {
            errors.push("cleanup replies timed out");
        }
        if errors.is_empty() {
            Ok(())
        } else {
            Err(std::io::Error::other(errors.join(", ")).into())
        }
    }

    pub(in super::super) async fn finish(
        &mut self,
        connection: &mut Connection,
        matcher: &mut Matcher,
    ) -> Result<()> {
        self.closing = true;
        let paused: Vec<_> = self
            .children
            .keys()
            .filter(|id| !self.resumed.contains(*id) && !self.detached.contains(*id))
            .cloned()
            .collect();
        let resume = tokio::time::timeout(
            Duration::from_secs(4),
            self.cleanup_phase(
                connection,
                matcher,
                &paused,
                "Runtime.runIfWaitingForDebugger",
            ),
        )
        .await
        .unwrap_or_else(|_| Err(std::io::Error::other("iframe cleanup resume deadline").into()));
        let attached: Vec<_> = self
            .children
            .keys()
            .filter(|id| !self.detached.contains(*id))
            .cloned()
            .collect();
        let detach = tokio::time::timeout(
            Duration::from_secs(4),
            self.cleanup_phase(connection, matcher, &attached, "Target.detachFromTarget"),
        )
        .await
        .unwrap_or_else(|_| Err(std::io::Error::other("iframe cleanup detach deadline").into()));
        match (resume, detach) {
            (Ok(()), Ok(())) => Ok(()),
            (a, b) => Err(std::io::Error::other(format!(
                "iframe cleanup resume={:?}; detach={:?}",
                a.err().map(|e| e.to_string()),
                b.err().map(|e| e.to_string())
            ))
            .into()),
        }
    }
}
