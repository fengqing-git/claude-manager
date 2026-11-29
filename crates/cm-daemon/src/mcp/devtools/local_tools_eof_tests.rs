use super::*;

use std::io;
use std::time::Duration;

use bytes::Bytes;
use tokio::io::{AsyncBufReadExt, AsyncReadExt, AsyncWriteExt, BufReader, DuplexStream};
use tokio::sync::mpsc;

use crate::mcp::devtools::protocol;
use crate::mcp::devtools::proxy::{Access, carry};
use crate::mcp::pipe::{GuestPipe, ToGuest};

struct Connection {
    guest: mpsc::Sender<Bytes>,
    _responses: mpsc::Receiver<ToGuest>,
    node_input: BufReader<DuplexStream>,
    node_output: DuplexStream,
    task: tokio::task::JoinHandle<io::Result<()>>,
}

fn connect(fixture: &Fixture) -> Connection {
    let (input, responses) = mpsc::channel(8);
    let (guest, output) = mpsc::channel(8);
    let (writer, node_input) = tokio::io::duplex(4096);
    let (node_output, reader) = tokio::io::duplex(4096);
    let access = Access::new(
        Service::new(std::path::PathBuf::new()),
        fixture.context.instance,
        Vec::new(),
    )
    .with_local_context(fixture.context.clone());
    let task = tokio::spawn(async move {
        carry(
            access,
            GuestPipe { input, output },
            reader,
            writer,
            &CancellationToken::new(),
            None,
        )
        .await
    });
    Connection {
        guest,
        _responses: responses,
        node_input: BufReader::new(node_input),
        node_output,
        task,
    }
}

async fn eof(reader: &mut BufReader<DuplexStream>) {
    let mut bytes = Vec::new();
    tokio::time::timeout(Duration::from_secs(1), reader.read_to_end(&mut bytes))
        .await
        .unwrap()
        .unwrap();
    assert!(bytes.is_empty());
}

#[tokio::test]
async fn guest_eof_cancels_a_queued_mutation_before_the_account_lock_is_released() {
    let fixture = Fixture::new();
    fixture.permission(ID, true).await;
    let held = fixture.context.update.lock().await;
    let mut connection = connect(&fixture);
    let set = protocol::wrap(
        "local_services",
        json!({"id":1,"method":"set","params":{"target":"guest","port":5173,"enabled":true}}),
    )
    .unwrap();
    connection.node_output.write_all(&set).await.unwrap();
    connection
        .node_output
        .write_all(&protocol::wrap("roots", json!({"id":1})).unwrap())
        .await
        .unwrap();
    let mut reply = String::new();
    connection.node_input.read_line(&mut reply).await.unwrap();
    assert_eq!(
        serde_json::from_str::<Value>(&reply).unwrap()["channel"],
        "roots"
    );
    tokio::task::yield_now().await;
    drop(connection.guest);
    eof(&mut connection.node_input).await;
    drop(held);
    let barrier = fixture.context.update.lock().await;
    assert!(
        fixture
            .context
            .services
            .list(fixture.context.instance)
            .await
            .unwrap()
            .is_empty()
    );
    drop(barrier);
    drop(connection.node_output);
    connection.task.await.unwrap().unwrap();
}

#[tokio::test]
async fn local_service_frames_after_guest_eof_are_rejected() {
    let fixture = Fixture::new();
    fixture.permission(ID, true).await;
    let mut connection = connect(&fixture);
    drop(connection.guest);
    eof(&mut connection.node_input).await;
    connection
        .node_output
        .write_all(
            &protocol::wrap(
                "local_services",
                json!({"id":1,"method":"list","params":{}}),
            )
            .unwrap(),
        )
        .await
        .unwrap();
    let outcome = tokio::time::timeout(Duration::from_secs(1), connection.task)
        .await
        .unwrap()
        .unwrap();
    assert_eq!(outcome.unwrap_err().kind(), io::ErrorKind::InvalidData);
}
