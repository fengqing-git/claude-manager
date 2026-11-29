//! Requires a staged official runtime. Run `cargo test -p cm-daemon staged_runtime -- --ignored`.
//! On Windows set BUILTIN_DEVTOOLS_FIXTURE_ROOT to the private staged runtime directory.

use super::*;
use bytes::Bytes;
use serde_json::{Value, json};
use tokio::sync::mpsc;

use crate::children::ChildRegistry;
use crate::mcp::host_process::HostProcess;
use crate::mcp::pipe::{GuestPipe, ToGuest};

async fn response(input: &mut mpsc::Receiver<ToGuest>, id: u64) -> Value {
    loop {
        let received = tokio::time::timeout(std::time::Duration::from_secs(30), input.recv())
            .await
            .unwrap();
        let Some(ToGuest::Data(bytes)) = received else {
            panic!("the staged runtime ended before replying");
        };
        let message: Value = serde_json::from_slice(&bytes).unwrap();
        if message["id"] == id {
            return message;
        }
    }
}

async fn request(output: &mpsc::Sender<Bytes>, message: Value) {
    let mut bytes = serde_json::to_vec(&message).unwrap();
    bytes.push(b'\n');
    output.send(Bytes::from(bytes)).await.unwrap();
}

fn runtime_root() -> PathBuf {
    std::env::var_os("BUILTIN_DEVTOOLS_FIXTURE_ROOT")
        .map(PathBuf::from)
        .unwrap_or_else(|| {
            Path::new(env!("CARGO_MANIFEST_DIR"))
                .join("../../target/mcp-stage/macos-arm64/mcp/chrome-devtools")
        })
}

#[tokio::test]
#[ignore = "requires pinned staged Node and official MCP package; never starts a browser"]
async fn staged_runtime_uses_the_daemon_bridge_without_browser_startup_or_provider_credentials() {
    let staged = runtime_root();
    let temporary = tempfile::tempdir().unwrap();
    let service = Service::new(temporary.path().join("instances"));
    let mut variables = vec![
        (
            "ANTHROPIC_AUTH_TOKEN".into(),
            "fixture-not-a-credential".into(),
        ),
        ("NODE_OPTIONS".into(), "--inspect=0.0.0.0:9222".into()),
    ];
    for name in ["SystemRoot", "WINDIR", "SystemDrive", "COMSPEC", "PATHEXT"] {
        if let Ok(value) = std::env::var(name) {
            variables.push((name.into(), value));
        }
    }
    let environment = Environment::from_pairs(variables);
    let instance = InstanceId::generate();
    let (launch, roots) = service
        .launch_bundle(
            instance,
            &[],
            &environment,
            bundle::Bundle::load(&staged, None).unwrap(),
        )
        .unwrap();
    assert!(!launch.is_host_control);
    assert!(
        !launch
            .env
            .iter()
            .any(|(name, _)| matches!(name.as_str(), "ANTHROPIC_AUTH_TOKEN" | "NODE_OPTIONS"))
    );
    let children = ChildRegistry::new(temporary.path().join("children"));
    let (process, stdin, stdout) = HostProcess::start(&launch, &children).unwrap();
    let (input, mut responses) = mpsc::channel(16);
    let (requests, output) = mpsc::channel(16);
    let cancel = CancellationToken::new();
    let task = tokio::spawn({
        let cancel = cancel.clone();
        async move {
            serve(
                Access::new(service, instance, roots),
                GuestPipe { input, output },
                stdout,
                stdin,
                &cancel,
            )
            .await
        }
    });
    request(&requests, json!({"jsonrpc":"2.0","id":1,"method":"initialize","params":{"protocolVersion":"2025-03-26","capabilities":{},"clientInfo":{"name":"cm-builtin-fixture","version":"1"}}})).await;
    let initialized = response(&mut responses, 1).await;
    assert!(initialized["result"]["serverInfo"]["name"].is_string());
    request(
        &requests,
        json!({"jsonrpc":"2.0","method":"notifications/initialized"}),
    )
    .await;
    request(
        &requests,
        json!({"jsonrpc":"2.0","id":2,"method":"tools/list"}),
    )
    .await;
    let listed = response(&mut responses, 2).await;
    let tools = listed["result"]["tools"].as_array().unwrap();
    assert_eq!(tools.len(), 35);
    for name in [
        "list_pages",
        "take_screenshot",
        "evaluate_script",
        "list_local_services",
        "set_local_service",
        "remove_local_service",
    ] {
        assert!(tools.iter().any(|tool| tool["name"] == name));
    }
    request(&requests, json!({"jsonrpc":"2.0","id":3,"method":"tools/call","params":{"name":"upload_file","arguments":{"uid":"fixture","filePath":"/not-authorized/fixture"}}})).await;
    let denied = response(&mut responses, 3).await;
    assert_eq!(denied["error"]["code"], -32602);
    assert_eq!(
        denied["error"]["message"],
        "File uploads are unavailable for managed browsers."
    );
    request(&requests, json!({"jsonrpc":"2.0","id":4,"method":"tools/call","params":{"name":"new_page","arguments":{"url":"about:blank","isolatedContext":"other-context"}}})).await;
    let denied = response(&mut responses, 4).await;
    assert_eq!(denied["error"]["code"], -32602);
    assert_eq!(
        denied["error"]["message"],
        "Managed DevTools uses the current account browser profile; omit isolatedContext."
    );
    request(
        &requests,
        json!({"jsonrpc":"2.0","id":5,"method":"tools/call","params":{
            "name":"list_local_services","arguments":{}
        }}),
    )
    .await;
    let unavailable = response(&mut responses, 5).await;
    assert_eq!(unavailable["result"]["isError"], true);
    drop(requests);
    tokio::time::timeout(std::time::Duration::from_secs(15), task)
        .await
        .unwrap()
        .unwrap()
        .unwrap();
    process.finish_verified().await.unwrap();
}

fn shared_folder(path: &Path) -> Folder {
    let info = cm_platform::inspect_folder(path).unwrap();
    Folder {
        id: cm_model::FolderId::generate(),
        path: info.path,
        identity: info.identity,
        created_at: jiff::Timestamp::now(),
    }
}

fn copied_inputs(state: &Path) -> Vec<String> {
    let mut values = Vec::new();
    for connection in std::fs::read_dir(state.join("artifacts")).unwrap() {
        for entry in std::fs::read_dir(connection.unwrap().path()).unwrap() {
            values.push(std::fs::read_to_string(entry.unwrap().path()).unwrap());
        }
    }
    values.sort();
    values
}

#[tokio::test]
#[ignore = "requires staged official Node/MCP; fresh roots only, no browser, provider, VM or hardware"]
async fn staged_runtime_checks_prefix_shared_roots_and_rejects_replacement_during_real_file_copy() {
    let temporary = tempfile::tempdir().unwrap();
    let base = temporary.path().canonicalize().unwrap();
    let first = base.join("shared");
    let second = base.join("shared-backend");
    let outside = base.join("unshared");
    for root in [&first, &second, &outside] {
        std::fs::create_dir(root).unwrap();
    }
    std::fs::write(first.join("input.txt"), "first authorized fixture").unwrap();
    std::fs::write(second.join("input.txt"), "second authorized fixture").unwrap();
    std::fs::write(outside.join("input.txt"), "not authorized").unwrap();
    let expected = vec![shared_folder(&first), shared_folder(&second)];
    let instance = InstanceId::generate();
    let service = Service::new(base.join("instances"));
    let environment = Environment::from_pairs(
        ["SystemRoot", "WINDIR", "SystemDrive", "COMSPEC", "PATHEXT"]
            .into_iter()
            .filter_map(|name| std::env::var(name).ok().map(|value| (name.into(), value))),
    );
    let (launch, roots) = service
        .launch_bundle(
            instance,
            &expected,
            &environment,
            bundle::Bundle::load(&runtime_root(), None).unwrap(),
        )
        .unwrap();
    assert_eq!(roots, expected);
    let state = launch.cwd.clone();
    let (process, stdin, stdout) =
        HostProcess::start(&launch, &ChildRegistry::new(base.join("node-children"))).unwrap();
    let (input, mut responses) = mpsc::channel(16);
    let (requests, output) = mpsc::channel(16);
    let task = tokio::spawn(async move {
        serve(
            Access::new(service, instance, roots),
            GuestPipe { input, output },
            stdout,
            stdin,
            &CancellationToken::new(),
        )
        .await
    });
    request(&requests, json!({"jsonrpc":"2.0","id":1,"method":"initialize","params":{"protocolVersion":"2025-03-26","capabilities":{},"clientInfo":{"name":"cm-shared-roots-fixture","version":"1"}}})).await;
    assert!(response(&mut responses, 1).await["result"]["serverInfo"].is_object());
    request(
        &requests,
        json!({"jsonrpc":"2.0","method":"notifications/initialized"}),
    )
    .await;
    request(
        &requests,
        json!({"jsonrpc":"2.0","id":2,"method":"tools/list"}),
    )
    .await;
    assert_eq!(
        response(&mut responses, 2).await["result"]["tools"]
            .as_array()
            .unwrap()
            .len(),
        32
    );
    for (index, root) in [&first, &second].into_iter().enumerate() {
        let id = index as u64 + 3;
        // The unknown tool exercises file preparation without requesting private CDP.
        request(&requests, json!({"jsonrpc":"2.0","id":id,"method":"tools/call","params":{"name":"cm-fixture-no-such-tool","arguments":{"sourcePath":root.join("input.txt")}}})).await;
        assert!(response(&mut responses, id).await["error"].is_object());
    }
    let copies = vec![
        "first authorized fixture".to_owned(),
        "second authorized fixture".to_owned(),
    ];
    assert_eq!(copied_inputs(&state), copies);
    request(&requests, json!({"jsonrpc":"2.0","id":5,"method":"tools/call","params":{"name":"cm-fixture-no-such-tool","arguments":{"sourcePath":outside.join("input.txt")}}})).await;
    assert_eq!(response(&mut responses, 5).await["error"]["code"], -32602);
    assert_eq!(copied_inputs(&state), copies);
    std::fs::rename(&first, base.join("preserved-original-root")).unwrap();
    std::fs::create_dir(&first).unwrap();
    std::fs::write(first.join("input.txt"), "replacement must not be copied").unwrap();
    request(&requests, json!({"jsonrpc":"2.0","id":6,"method":"tools/call","params":{"name":"cm-fixture-no-such-tool","arguments":{"sourcePath":first.join("input.txt")}}})).await;
    let error = tokio::time::timeout(std::time::Duration::from_secs(15), task)
        .await
        .unwrap()
        .unwrap()
        .unwrap_err();
    assert_eq!(error.kind(), std::io::ErrorKind::PermissionDenied);
    assert!(responses.recv().await.is_none());
    assert_eq!(copied_inputs(&state), copies);
    process.stop().await;
}
