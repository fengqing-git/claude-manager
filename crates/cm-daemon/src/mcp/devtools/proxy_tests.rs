use super::*;
use serde_json::json;
use tokio::io::{AsyncBufRead, AsyncBufReadExt};
use tokio::io::{AsyncReadExt, DuplexStream};
use tokio::sync::mpsc;

struct Fixture {
    requests: mpsc::Sender<Bytes>,
    responses: mpsc::Receiver<ToGuest>,
    child_input: DuplexStream,
    child_output: DuplexStream,
    cancel: CancellationToken,
    task: tokio::task::JoinHandle<io::Result<()>>,
    service: Arc<Service>,
    instance: InstanceId,
}

fn fixture(capacity: usize) -> Fixture {
    fixture_with_roots(capacity, Vec::new())
}

fn fixture_with_roots(capacity: usize, roots: Vec<Folder>) -> Fixture {
    let (input, responses) = mpsc::channel(1);
    let (requests, output) = mpsc::channel(1);
    let (writer, child_input) = tokio::io::duplex(capacity);
    let (child_output, reader) = tokio::io::duplex(capacity);
    let cancel = CancellationToken::new();
    let service = Service::new(std::env::temp_dir());
    let instance = InstanceId::generate();
    let task = tokio::spawn({
        let cancel = cancel.clone();
        let service = Arc::clone(&service);
        async move {
            serve(
                Access::new(service, instance, roots),
                GuestPipe { input, output },
                reader,
                writer,
                &cancel,
            )
            .await
        }
    });
    Fixture {
        requests,
        responses,
        child_input,
        child_output,
        cancel,
        task,
        service,
        instance,
    }
}

fn shared_folder(path: &std::path::Path) -> Folder {
    let info = cm_platform::inspect_folder(path).unwrap();
    Folder {
        id: cm_model::FolderId::generate(),
        path: info.path,
        identity: info.identity,
        created_at: jiff::Timestamp::now(),
    }
}

async fn host_reply(reader: &mut (impl AsyncBufRead + Unpin)) -> serde_json::Value {
    let mut raw = String::new();
    reader.read_line(&mut raw).await.unwrap();
    serde_json::from_str(&raw).unwrap()
}

#[tokio::test]
async fn local_tools_without_a_daemon_reply_unavailable_without_breaking_mcp() {
    let mut fixture = fixture(4096);
    let mut reader = BufReader::new(&mut fixture.child_input);
    fixture
        .child_output
        .write_all(
            &protocol::wrap(
                "local_services",
                json!({"id":1,"method":"list","params":{}}),
            )
            .unwrap(),
        )
        .await
        .unwrap();
    let reply = host_reply(&mut reader).await;
    assert_eq!(reply["channel"], "local_services");
    assert_eq!(reply["message"]["id"], 1);
    assert_eq!(reply["message"]["error"]["code"], "unavailable");
    assert!(fixture.responses.try_recv().is_err());
    fixture
        .child_output
        .write_all(&protocol::wrap("mcp", json!({"jsonrpc":"2.0","id":7,"result":{}})).unwrap())
        .await
        .unwrap();
    assert!(matches!(
        fixture.responses.recv().await,
        Some(ToGuest::Data(_))
    ));
    fixture.cancel.cancel();
    fixture.task.await.unwrap().unwrap();
}

#[tokio::test]
async fn guest_forged_local_services_channel_stays_inside_the_mcp_message() {
    let mut fixture = fixture(4096);
    let forged = json!({"v":1,"channel":"local_services","message":{
        "id":1,"method":"set","params":{"target":"host","port":80,"enabled":true}
    }});
    fixture
        .requests
        .send(Bytes::from(format!("{forged}\n")))
        .await
        .unwrap();
    let received = host_reply(&mut BufReader::new(&mut fixture.child_input)).await;
    assert_eq!(received["channel"], "mcp");
    assert_eq!(received["message"], forged);
    assert!(fixture.responses.try_recv().is_err());
    fixture.cancel.cancel();
    fixture.task.await.unwrap().unwrap();
}

#[tokio::test]
async fn local_service_request_ids_cannot_be_replayed_after_the_reply() {
    let mut fixture = fixture(4096);
    let frame = protocol::wrap(
        "local_services",
        json!({"id":1,"method":"list","params":{}}),
    )
    .unwrap();
    fixture.child_output.write_all(&frame).await.unwrap();
    let mut reader = BufReader::new(&mut fixture.child_input);
    assert_eq!(host_reply(&mut reader).await["message"]["id"], 1);
    fixture.child_output.write_all(&frame).await.unwrap();
    assert_eq!(
        fixture.task.await.unwrap().unwrap_err().kind(),
        io::ErrorKind::InvalidData
    );
}

#[tokio::test]
async fn metadata_checks_the_original_connection_roots_after_a_real_replacement() {
    let temporary = tempfile::tempdir().unwrap();
    let root = temporary.path().join("shared");
    std::fs::create_dir(&root).unwrap();
    let expected = shared_folder(&root);
    let mut fixture = fixture_with_roots(4096, vec![expected.clone()]);
    fixture.service.record_grants(fixture.instance, &[expected]);
    let mut replies = BufReader::new(&mut fixture.child_input);
    fixture
        .child_output
        .write_all(&protocol::wrap("roots", json!({"id":1})).unwrap())
        .await
        .unwrap();
    assert_eq!(
        host_reply(&mut replies).await,
        json!({"v":1,"channel":"roots","message":{"id":1,"valid":true}})
    );
    assert!(fixture.responses.try_recv().is_err());
    std::fs::rename(&root, temporary.path().join("preserved-root")).unwrap();
    std::fs::create_dir(&root).unwrap();
    fixture
        .service
        .record_grants(fixture.instance, &[shared_folder(&root)]);
    fixture
        .child_output
        .write_all(&protocol::wrap("roots", json!({"id":2})).unwrap())
        .await
        .unwrap();
    assert_eq!(
        host_reply(&mut replies).await,
        json!({"v":1,"channel":"roots","message":{"id":2,"valid":false}})
    );
    assert_eq!(
        fixture.task.await.unwrap().unwrap_err().kind(),
        io::ErrorKind::PermissionDenied
    );
    assert!(fixture.responses.recv().await.is_none());
}

#[tokio::test]
async fn metadata_cannot_name_another_root_or_replay_an_acknowledged_id() {
    let mut first = fixture(4096);
    let mut replies = BufReader::new(&mut first.child_input);
    first
        .child_output
        .write_all(&protocol::wrap("roots", json!({"id":7})).unwrap())
        .await
        .unwrap();
    assert_eq!(
        host_reply(&mut replies).await["message"],
        json!({"id":7,"valid":true})
    );
    first
        .child_output
        .write_all(&protocol::wrap("roots", json!({"id":7})).unwrap())
        .await
        .unwrap();
    assert!(first.task.await.unwrap().is_err());

    let mut fixture = fixture(4096);
    fixture
        .child_output
        .write_all(&protocol::wrap("roots", json!({"id":1,"path":"/other-account"})).unwrap())
        .await
        .unwrap();
    assert!(fixture.task.await.unwrap().is_err());
    assert!(fixture.responses.recv().await.is_none());
}

#[tokio::test(start_paused = true)]
async fn cancelling_metadata_interrupts_a_node_that_is_not_reading_the_reply() {
    let mut fixture = fixture(1);
    fixture
        .child_output
        .write_all(&protocol::wrap("roots", json!({"id":1})).unwrap())
        .await
        .unwrap();
    tokio::task::yield_now().await;
    fixture.cancel.cancel();
    let _ = tokio::time::timeout(Duration::from_secs(1), fixture.task)
        .await
        .unwrap()
        .unwrap();
}

#[tokio::test(start_paused = true)]
async fn guest_requests_do_not_discard_a_partially_received_node_reply() {
    let mut fixture = fixture(4096);
    let reply = json!({"jsonrpc":"2.0","id":1,"result":{"tools":[]}});
    let frame = protocol::wrap("mcp", reply.clone()).unwrap();
    fixture.child_output.write_all(&frame[..7]).await.unwrap();
    tokio::task::yield_now().await;
    fixture
        .requests
        .send(Bytes::from_static(b"{\"id\":2}\n"))
        .await
        .unwrap();
    let mut child = BufReader::new(&mut fixture.child_input);
    let received = protocol::read(&mut child).await.unwrap().unwrap();
    assert_eq!(
        protocol::unwrap(received).unwrap(),
        ("mcp".into(), json!({"id":2}))
    );
    fixture.child_output.write_all(&frame[7..]).await.unwrap();
    let Some(ToGuest::Data(bytes)) = fixture.responses.recv().await else {
        panic!("missing reply");
    };
    assert_eq!(
        serde_json::from_slice::<serde_json::Value>(&bytes).unwrap(),
        reply
    );
    fixture.cancel.cancel();
    let _ = fixture.task.await.unwrap();
}

#[tokio::test(start_paused = true)]
async fn revoking_access_interrupts_a_blocked_node_stdin() {
    let fixture = fixture(1);
    fixture
        .requests
        .send(Bytes::from_static(b"{\"id\":1}\n"))
        .await
        .unwrap();
    tokio::task::yield_now().await;
    fixture.cancel.cancel();
    let _ = tokio::time::timeout(Duration::from_secs(1), fixture.task)
        .await
        .unwrap()
        .unwrap();
}

#[tokio::test(start_paused = true)]
async fn revoking_access_interrupts_a_guest_that_stops_reading_replies() {
    let mut fixture = fixture(4096);
    let frame = protocol::wrap("mcp", json!({"id":1,"result":{}})).unwrap();
    for _ in 0..3 {
        fixture.child_output.write_all(&frame).await.unwrap();
    }
    tokio::task::yield_now().await;
    fixture.cancel.cancel();
    let _ = tokio::time::timeout(Duration::from_secs(1), fixture.task)
        .await
        .unwrap()
        .unwrap();
}

#[tokio::test(start_paused = true)]
async fn guest_eof_allows_the_final_node_reply_before_closing_guest_input() {
    let mut fixture = fixture(4096);
    drop(fixture.requests);
    let mut bytes = Vec::new();
    fixture.child_input.read_to_end(&mut bytes).await.unwrap();
    let frame = protocol::wrap("mcp", json!({"id":1,"result":{}})).unwrap();
    fixture.child_output.write_all(&frame).await.unwrap();
    drop(fixture.child_output);
    assert!(matches!(
        fixture.responses.recv().await,
        Some(ToGuest::Data(_))
    ));
    assert!(matches!(fixture.responses.recv().await, Some(ToGuest::Eof)));
    fixture.task.await.unwrap().unwrap();
}

#[cfg(unix)]
#[tokio::test]
async fn real_child_pipes_receive_eof_and_exit_without_waiting_for_a_timeout() {
    use crate::children::ChildRegistry;
    use crate::mcp::host_process::{HostProcess, Launch};
    let temporary = tempfile::tempdir().unwrap();
    let launch = Launch {
        program: "/bin/cat".into(),
        args: Vec::new(),
        env: Vec::new(),
        cwd: temporary.path().to_owned(),
        server: "fixture-stdio".into(),
        is_host_control: false,
    };
    let (process, stdin, stdout) =
        HostProcess::start(&launch, &ChildRegistry::new(temporary.path().join("pids"))).unwrap();
    let (input, mut responses) = mpsc::channel(1);
    let (requests, output) = mpsc::channel(1);
    let task = tokio::spawn(async move {
        serve(
            Access::new(
                Service::new(std::path::PathBuf::new()),
                InstanceId::generate(),
                Vec::new(),
            ),
            GuestPipe { input, output },
            stdout,
            stdin,
            &CancellationToken::new(),
        )
        .await
    });
    requests
        .send(Bytes::from_static(b"{\"id\":1}\n"))
        .await
        .unwrap();
    assert!(matches!(responses.recv().await, Some(ToGuest::Data(_))));
    drop(requests);
    assert!(matches!(responses.recv().await, Some(ToGuest::Eof)));
    tokio::time::timeout(Duration::from_secs(2), task)
        .await
        .unwrap()
        .unwrap()
        .unwrap();
    process.finish().await;
}

#[tokio::test]
async fn screen_recording_is_refused_without_reaching_the_browser() {
    let mut fixture = fixture(4096);
    let mut reader = BufReader::new(&mut fixture.child_input);

    // Claude Code calls the tool: it gets a clear error and the MCP server never sees the call.
    let call = json!({"jsonrpc":"2.0","id":5,"method":"tools/call","params":{"name":"screencast_start","arguments":{}}});
    fixture
        .requests
        .send(Bytes::from(format!("{call}\n")))
        .await
        .unwrap();
    let Some(ToGuest::Data(answer)) = fixture.responses.recv().await else {
        panic!("expected an answer for Claude Code");
    };
    let answer: serde_json::Value = serde_json::from_slice(&answer).unwrap();
    assert_eq!(answer["id"], 5);
    assert_eq!(answer["result"]["isError"], true);
    let next = json!({"jsonrpc":"2.0","id":6,"method":"tools/list"});
    fixture
        .requests
        .send(Bytes::from(format!("{next}\n")))
        .await
        .unwrap();
    let forwarded = host_reply(&mut reader).await;
    assert_eq!(forwarded["message"], next);

    // The tool list Claude Code sees leaves the recording tools out.
    fixture
        .child_output
        .write_all(
            &protocol::wrap(
                "mcp",
                json!({"jsonrpc":"2.0","id":6,"result":{"tools":[
                    {"name":"take_screenshot"},{"name":"screencast_start"},{"name":"screencast_stop"}
                ]}}),
            )
            .unwrap(),
        )
        .await
        .unwrap();
    let Some(ToGuest::Data(listed)) = fixture.responses.recv().await else {
        panic!("expected the tool list");
    };
    let listed: serde_json::Value = serde_json::from_slice(&listed).unwrap();
    assert_eq!(
        listed["result"]["tools"],
        json!([{"name":"take_screenshot"}])
    );

    // The CDP request itself is answered here; without a daemon, reaching for the browser
    // would have closed Node's CDP connection instead.
    fixture
        .child_output
        .write_all(
            &protocol::wrap(
                "cdp",
                json!({"id":11,"sessionId":"S1","method":"Page.startScreenRecording","params":{}}),
            )
            .unwrap(),
        )
        .await
        .unwrap();
    let refused = host_reply(&mut reader).await;
    assert_eq!(refused["channel"], "cdp");
    assert_eq!(refused["message"]["id"], 11);
    assert_eq!(refused["message"]["sessionId"], "S1");
    assert_eq!(refused["message"]["error"]["code"], -32000);
    assert!(!fixture.task.is_finished());
    fixture.cancel.cancel();
    fixture.task.await.unwrap().unwrap();
}
