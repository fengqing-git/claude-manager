//! Bounded, correlated QMP messages over the owned child's standard streams.

use std::time::Duration;

use serde_json::{Value, json};
use tokio::io::{AsyncBufRead, AsyncBufReadExt, AsyncWrite, AsyncWriteExt};

use crate::VmError;

const MESSAGE_LIMIT: usize = 256 * 1024;
const EVENT_LIMIT: usize = 1024;
const TIMEOUT: Duration = Duration::from_secs(10);

pub struct Qmp<R, W> {
    reader: R,
    writer: W,
    next_id: u64,
    usable: bool,
}

impl<R: AsyncBufRead + Unpin, W: AsyncWrite + Unpin> Qmp<R, W> {
    pub async fn negotiate(reader: R, writer: W) -> Result<Self, VmError> {
        let mut qmp = Self {
            reader,
            writer,
            next_id: 1,
            usable: true,
        };
        let greeting = tokio::time::timeout(TIMEOUT, qmp.read_message())
            .await
            .map_err(|_| VmError::Timeout {
                operation: "QMP greeting",
                timeout: TIMEOUT,
            })??;
        if greeting.get("QMP").and_then(Value::as_object).is_none() {
            return Err(VmError::Protocol("missing QMP greeting".into()));
        }
        qmp.execute("qmp_capabilities").await?;
        Ok(qmp)
    }

    pub async fn execute(&mut self, command: &'static str) -> Result<Value, VmError> {
        self.command(command, None).await
    }

    #[cfg(any(windows, test))]
    pub(super) async fn read_boot_console(
        &mut self,
        console: super::boot_diagnostics::Console,
    ) -> Result<Vec<u8>, VmError> {
        let value = self.command("ringbuf-read", Some(console)).await?;
        super::boot_diagnostics::decode(value)
    }

    async fn command(
        &mut self,
        command: &'static str,
        console: Option<BootConsole>,
    ) -> Result<Value, VmError> {
        if !self.usable {
            return Err(VmError::ChannelClosed);
        }
        // A cancelled/timed-out request cannot be reused: a late reply may still arrive.
        self.usable = false;
        let result = tokio::time::timeout(TIMEOUT, self.exchange(command, console))
            .await
            .map_err(|_| VmError::Timeout {
                operation: "QMP command",
                timeout: TIMEOUT,
            })?;
        // QEMU's own error reply ends the exchange cleanly; anything else may leave a reply behind.
        if matches!(result, Ok(_) | Err(VmError::OperationFailed { .. })) {
            self.usable = true;
        }
        result
    }

    async fn exchange(
        &mut self,
        command: &'static str,
        console: Option<BootConsole>,
    ) -> Result<Value, VmError> {
        let id = self.next_id;
        self.next_id = self
            .next_id
            .checked_add(1)
            .ok_or_else(|| VmError::Protocol("QMP identifier exhausted".into()))?;
        let request = match console {
            #[cfg(any(windows, test))]
            Some(console) => console.request(id),
            _ => json!({"execute": command, "id": id}),
        };
        let mut encoded =
            serde_json::to_vec(&request).map_err(|error| VmError::Protocol(error.to_string()))?;
        encoded.push(b'\n');
        self.writer
            .write_all(&encoded)
            .await
            .map_err(VmError::io("writing QMP command"))?;
        self.writer
            .flush()
            .await
            .map_err(VmError::io("flushing QMP command"))?;
        for _ in 0..EVENT_LIMIT {
            let message = self.read_message().await?;
            if message.get("event").and_then(Value::as_str).is_some() {
                continue;
            }
            if message.get("id").and_then(Value::as_u64) != Some(id) {
                return Err(VmError::Protocol(
                    "QMP reply has an unexpected identifier".into(),
                ));
            }
            if let Some(error) = message.get("error") {
                return Err(VmError::OperationFailed {
                    operation: command,
                    message: error.to_string(),
                });
            }
            return message
                .get("return")
                .cloned()
                .ok_or_else(|| VmError::Protocol("QMP reply has no result".into()));
        }
        Err(VmError::Protocol(
            "too many QMP events without a reply".into(),
        ))
    }

    async fn read_message(&mut self) -> Result<Value, VmError> {
        let mut bytes = Vec::new();
        loop {
            let available = self
                .reader
                .fill_buf()
                .await
                .map_err(VmError::io("reading QMP"))?;
            if available.is_empty() {
                return Err(VmError::ChannelClosed);
            }
            let count = available
                .iter()
                .position(|byte| *byte == b'\n')
                .map_or(available.len(), |pos| pos + 1);
            if bytes.len() + count > MESSAGE_LIMIT {
                return Err(VmError::Protocol("QMP message exceeds limit".into()));
            }
            let complete = available[count - 1] == b'\n';
            bytes.extend_from_slice(&available[..count]);
            self.reader.consume(count);
            if complete {
                break;
            }
        }
        let value: Value = serde_json::from_slice(&bytes).map_err(|error| {
            #[cfg(windows)]
            {
                super::diagnostics::malformed_message(&error, &bytes, true)
            }
            #[cfg(not(windows))]
            {
                VmError::Protocol(error.to_string())
            }
        })?;
        if !value.is_object() {
            return Err(VmError::Protocol("QMP message is not an object".into()));
        }
        Ok(value)
    }
}

#[cfg(any(windows, test))]
type BootConsole = super::boot_diagnostics::Console;
#[cfg(not(any(windows, test)))]
type BootConsole = ();

#[cfg(test)]
mod tests {
    use super::*;
    use tokio::io::{AsyncReadExt, BufReader};

    #[cfg(not(windows))]
    #[tokio::test]
    async fn non_windows_parse_failure_messages_are_unchanged() {
        let bytes = b"not QMP\n";
        let original = serde_json::from_slice::<Value>(bytes)
            .unwrap_err()
            .to_string();
        let result = Qmp::negotiate(BufReader::new(bytes.as_slice()), tokio::io::sink()).await;
        let Err(VmError::Protocol(message)) = result else {
            panic!("malformed JSON must remain a protocol error");
        };
        assert_eq!(message, original);
    }

    #[tokio::test]
    async fn negotiates_and_correlates_replies_around_events() {
        let (client, server) = tokio::io::duplex(4096);
        let peer = tokio::spawn(async move {
            let (input, mut output) = tokio::io::split(server);
            let mut input = BufReader::new(input);
            output
                .write_all(b"{\"QMP\":{\"version\":{}}}\n")
                .await
                .unwrap();
            let mut line = String::new();
            input.read_line(&mut line).await.unwrap();
            assert_eq!(
                serde_json::from_str::<Value>(&line).unwrap()["execute"],
                "qmp_capabilities"
            );
            output
                .write_all(b"{\"return\":{},\"id\":1}\n")
                .await
                .unwrap();
            line.clear();
            input.read_line(&mut line).await.unwrap();
            assert_eq!(
                serde_json::from_str::<Value>(&line).unwrap()["execute"],
                "cont"
            );
            output
                .write_all(b"{\"event\":\"RESUME\"}\n{\"return\":{},\"id\":2}\n")
                .await
                .unwrap();
        });
        let (reader, writer) = tokio::io::split(client);
        let mut qmp = Qmp::negotiate(BufReader::new(reader), writer)
            .await
            .unwrap();
        qmp.execute("cont").await.unwrap();
        peer.await.unwrap();
    }

    #[tokio::test]
    async fn boot_console_read_uses_a_fixed_request_and_decodes_binary() {
        let (client, server) = tokio::io::duplex(4096);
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
            line.clear();
            input.read_line(&mut line).await.unwrap();
            assert_eq!(
                serde_json::from_str::<Value>(&line).unwrap(),
                super::super::boot_diagnostics::Console::Uart.request(2),
            );
            output
                .write_all(b"{\"return\":\"aGVsbG8A\",\"id\":2}\n")
                .await
                .unwrap();
        });
        let (reader, writer) = tokio::io::split(client);
        let mut qmp = Qmp::negotiate(BufReader::new(reader), writer)
            .await
            .unwrap();
        assert_eq!(
            qmp.read_boot_console(super::super::boot_diagnostics::Console::Uart)
                .await
                .unwrap(),
            b"hello\0",
        );
        peer.await.unwrap();
    }

    #[tokio::test(start_paused = true)]
    async fn a_console_deadline_cancels_without_reusing_a_late_reply() {
        let (_peer, input) = tokio::io::duplex(4096);
        let mut qmp = Qmp {
            reader: BufReader::new(input),
            writer: tokio::io::sink(),
            next_id: 1,
            usable: true,
        };
        assert!(
            tokio::time::timeout(
                Duration::from_secs(2),
                qmp.read_boot_console(super::super::boot_diagnostics::Console::Uart),
            )
            .await
            .is_err()
        );
        assert!(matches!(
            qmp.execute("query-status").await,
            Err(VmError::ChannelClosed)
        ));
    }

    #[tokio::test]
    async fn refuses_reply_for_another_request_and_poisoned_channel() {
        let input =
            b"{\"QMP\":{}}\n{\"return\":{},\"id\":1}\n{\"return\":{},\"id\":99}\n".as_slice();
        let mut qmp = Qmp::negotiate(BufReader::new(input), tokio::io::sink())
            .await
            .unwrap();
        assert!(matches!(
            qmp.execute("cont").await,
            Err(VmError::Protocol(_))
        ));
        assert!(matches!(
            qmp.execute("cont").await,
            Err(VmError::ChannelClosed)
        ));
    }

    #[tokio::test]
    async fn rejects_unbounded_message_before_allocating_the_whole_input() {
        let bytes = vec![b'x'; MESSAGE_LIMIT + 4096];
        let mut reader = BufReader::new(bytes.as_slice());
        let result = Qmp::negotiate(&mut reader, tokio::io::sink()).await;
        assert!(matches!(result, Err(VmError::Protocol(_))));
        let mut remaining = Vec::new();
        reader.read_to_end(&mut remaining).await.unwrap();
        assert!(!remaining.is_empty());
    }
}
