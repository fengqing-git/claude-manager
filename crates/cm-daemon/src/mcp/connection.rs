//! One connection from an account: its bytes carried between the `attach` program in Linux
//! and the server's program or TCP connection on this computer, until both sides are done.

use std::future::pending;
use std::pin::pin;
use std::time::Duration;

use bytes::Bytes;
use tokio::io::{AsyncRead, AsyncReadExt, AsyncWrite, AsyncWriteExt};
use tokio::time::Instant;
use tokio_util::sync::CancellationToken;

use super::pipe::{GuestPipe, ToGuest};

const CHUNK: usize = 64 * 1024;
/// Once one side is done, how long the other may take.
const GRACE: Duration = Duration::from_secs(30);

/// Carries bytes both ways until both ends are done, one end has been done for [`GRACE`],
/// or `cancel` fires.
pub(crate) async fn splice<R, W>(
    pipe: GuestPipe,
    mut host_output: R,
    mut host_input: W,
    cancel: &CancellationToken,
) where
    R: AsyncRead + Unpin,
    W: AsyncWrite + Unpin,
{
    let GuestPipe { input, mut output } = pipe;
    let to_host = async move {
        while let Some(bytes) = output.recv().await {
            if host_input.write_all(&bytes).await.is_err() {
                break;
            }
        }
        // A pipe only closes when dropped, which tells the program its input ended.
        let _ = host_input.shutdown().await;
        drop(host_input);
    };
    let to_guest = async {
        let mut buffer = vec![0; CHUNK];
        loop {
            match host_output.read(&mut buffer).await {
                Ok(0) | Err(_) => break,
                Ok(count) => {
                    let chunk = Bytes::copy_from_slice(&buffer[..count]);
                    if input.send(ToGuest::Data(chunk)).await.is_err() {
                        return;
                    }
                }
            }
        }
        let _ = input.send(ToGuest::Eof).await;
    };
    let mut to_host = pin!(to_host);
    let mut to_guest = pin!(to_guest);
    let (mut is_host_done, mut is_guest_done) = (false, false);
    let mut deadline: Option<Instant> = None;
    loop {
        let grace = async {
            match deadline {
                Some(deadline) => tokio::time::sleep_until(deadline).await,
                None => pending().await,
            }
        };
        tokio::select! {
            () = &mut to_host, if !is_host_done => is_host_done = true,
            () = &mut to_guest, if !is_guest_done => is_guest_done = true,
            () = grace => {
                cancel.cancel();
                return;
            }
            () = cancel.cancelled() => return,
            () = input.closed() => {
                cancel.cancel();
                return;
            }
        }
        if is_host_done && is_guest_done {
            return;
        }
        deadline.get_or_insert(Instant::now() + GRACE);
    }
}

#[cfg(test)]
mod tests {
    use tokio::io::duplex;

    use super::*;
    use crate::mcp::pipe::testing;

    #[tokio::test]
    async fn carries_both_ways_and_passes_on_the_end_of_input() {
        let (pipe, mut program) = testing::pipe();
        let (host_side, mut server) = duplex(1024);
        let (host_output, host_input) = tokio::io::split(host_side);
        let cancel = CancellationToken::new();
        let carrying = tokio::spawn(async move {
            splice(pipe, host_output, host_input, &cancel).await;
        });
        program
            .writes
            .send(Bytes::from_static(b"{\"id\":1}\n"))
            .await
            .unwrap();
        let mut request = [0; 9];
        server.read_exact(&mut request).await.unwrap();
        assert_eq!(&request, b"{\"id\":1}\n");
        server.write_all(b"{\"result\":{}}\n").await.unwrap();
        let Some(ToGuest::Data(reply)) = program.reads.recv().await else {
            panic!("expected the reply");
        };
        assert_eq!(&reply[..], b"{\"result\":{}}\n");
        // Linux closes its side: the server reads end of file, answers, and closes too.
        drop(program.writes);
        let mut rest = Vec::new();
        server.read_to_end(&mut rest).await.unwrap();
        assert!(rest.is_empty());
        server.write_all(b"bye").await.unwrap();
        drop(server);
        let Some(ToGuest::Data(last)) = program.reads.recv().await else {
            panic!("expected the last words");
        };
        assert_eq!(&last[..], b"bye");
        assert!(matches!(program.reads.recv().await, Some(ToGuest::Eof)));
        carrying.await.unwrap();
    }

    #[tokio::test(start_paused = true)]
    async fn a_side_that_never_finishes_is_given_up_on() {
        let (pipe, program) = testing::pipe();
        let (host_side, server) = duplex(1024);
        let (host_output, host_input) = tokio::io::split(host_side);
        let cancel = CancellationToken::new();
        // The server never closes; Linux has closed its side already.
        drop(program.writes);
        let started = Instant::now();
        splice(pipe, host_output, host_input, &cancel).await;
        assert!(started.elapsed() >= GRACE);
        drop(server);
    }

    #[tokio::test]
    async fn cancelling_ends_it_at_once() {
        let (pipe, _program) = testing::pipe();
        let (host_side, _server) = duplex(1024);
        let (host_output, host_input) = tokio::io::split(host_side);
        let cancel = CancellationToken::new();
        cancel.cancel();
        splice(pipe, host_output, host_input, &cancel).await;
    }

    #[tokio::test]
    async fn a_closed_guest_channel_ends_both_directions_without_waiting() {
        let (pipe, program) = testing::pipe();
        let (host_side, _server) = duplex(1024);
        let (host_output, host_input) = tokio::io::split(host_side);
        drop(program.reads);
        let cancel = CancellationToken::new();
        tokio::time::timeout(
            Duration::from_secs(1),
            splice(pipe, host_output, host_input, &cancel),
        )
        .await
        .expect("a closed guest must not leave the host connection running");
        assert!(cancel.is_cancelled());
    }
}
