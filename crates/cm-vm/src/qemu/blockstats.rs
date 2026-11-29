//! The root disk's counters from QMP `query-blockstats`, read only when usage is asked for.

use tokio::io::{AsyncBufRead, AsyncWrite};

use super::Qmp;
use crate::DiskCounters;
use crate::usage::root_disk_counters;

/// Asks QEMU until the first refusal, which is logged once at debug; after that the VM has no
/// disk counters, so a QEMU (or Windows runtime service) that cannot answer is never asked again.
#[derive(Debug, Default)]
pub(super) struct Blockstats {
    is_refused: bool,
}

impl Blockstats {
    pub(super) async fn read<R, W>(&mut self, qmp: &mut Qmp<R, W>) -> Option<DiskCounters>
    where
        R: AsyncBufRead + Unpin,
        W: AsyncWrite + Unpin,
    {
        if self.is_refused {
            return None;
        }
        let counters = match qmp.execute("query-blockstats").await {
            Ok(reply) => root_disk_counters(&reply),
            Err(error) => {
                tracing::debug!(%error, "QEMU did not give the disk counters");
                None
            }
        };
        if counters.is_none() {
            tracing::debug!("the VM has no disk counters; not asking again");
            self.is_refused = true;
        }
        counters
    }
}

#[cfg(test)]
mod tests {
    use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader, DuplexStream, ReadHalf, WriteHalf};

    use super::*;

    type TestQmp = Qmp<BufReader<ReadHalf<DuplexStream>>, WriteHalf<DuplexStream>>;

    /// A QEMU that answers `qmp_capabilities`, then each command with the reply listed for it,
    /// and says which commands it was sent.
    async fn qemu(
        replies: Vec<(&'static str, &'static str)>,
    ) -> (TestQmp, tokio::task::JoinHandle<Vec<String>>) {
        let (client, server) = tokio::io::duplex(64 * 1024);
        let peer = tokio::spawn(async move {
            let (input, mut output) = tokio::io::split(server);
            let mut input = BufReader::new(input);
            output.write_all(b"{\"QMP\":{}}\n").await.unwrap();
            let mut line = String::new();
            input.read_line(&mut line).await.unwrap();
            output
                .write_all(b"{\"return\":{},\"id\":1}\n")
                .await
                .unwrap();
            let mut asked = Vec::new();
            for (id, (command, reply)) in (2..).zip(replies) {
                line.clear();
                if input.read_line(&mut line).await.unwrap() == 0 {
                    break;
                }
                let request: serde_json::Value = serde_json::from_str(&line).unwrap();
                assert_eq!(request["execute"], command);
                asked.push(command.to_owned());
                let message = reply.replace("ID", &id.to_string());
                output.write_all(message.as_bytes()).await.unwrap();
            }
            asked
        });
        let (reader, writer) = tokio::io::split(client);
        let qmp = Qmp::negotiate(BufReader::new(reader), writer)
            .await
            .unwrap();
        (qmp, peer)
    }

    const ROOT_10_20: &str = "{\"return\":[{\"device\":\"root\",\"stats\":{\"rd_bytes\":10,\"wr_bytes\":20}}],\"id\":ID}\n";
    const ROOT_15_40: &str = "{\"return\":[{\"device\":\"root\",\"stats\":{\"rd_bytes\":15,\"wr_bytes\":40}}],\"id\":ID}\n";

    #[tokio::test]
    async fn reads_the_counters_each_time_it_is_asked() {
        let (mut qmp, peer) = qemu(vec![
            ("query-blockstats", ROOT_10_20),
            ("query-blockstats", ROOT_15_40),
        ])
        .await;
        let mut blockstats = Blockstats::default();
        let first = blockstats.read(&mut qmp).await.unwrap();
        let second = blockstats.read(&mut qmp).await.unwrap();
        assert_eq!((first.read_bytes, first.written_bytes), (10, 20));
        assert_eq!((second.read_bytes, second.written_bytes), (15, 40));
        drop(qmp);
        assert_eq!(peer.await.unwrap().len(), 2);
    }

    #[tokio::test]
    async fn a_refusal_is_final_and_leaves_qmp_usable() {
        let (mut qmp, peer) = qemu(vec![
            (
                "query-blockstats",
                "{\"error\":{\"class\":\"CommandNotFound\",\"desc\":\"no\"},\"id\":ID}\n",
            ),
            ("system_powerdown", "{\"return\":{},\"id\":ID}\n"),
        ])
        .await;
        let mut blockstats = Blockstats::default();
        assert_eq!(blockstats.read(&mut qmp).await, None);
        assert_eq!(blockstats.read(&mut qmp).await, None);
        qmp.execute("system_powerdown").await.unwrap();
        drop(qmp);
        assert_eq!(
            peer.await.unwrap(),
            ["query-blockstats", "system_powerdown"]
        );
    }

    #[tokio::test]
    async fn a_reply_without_the_root_disk_is_final_too() {
        let (mut qmp, peer) = qemu(vec![(
            "query-blockstats",
            "{\"return\":[{\"device\":\"seed\",\"stats\":{\"rd_bytes\":1,\"wr_bytes\":0}}],\"id\":ID}\n",
        )])
        .await;
        let mut blockstats = Blockstats::default();
        assert_eq!(blockstats.read(&mut qmp).await, None);
        assert_eq!(blockstats.read(&mut qmp).await, None);
        drop(qmp);
        assert_eq!(peer.await.unwrap().len(), 1);
    }
}
