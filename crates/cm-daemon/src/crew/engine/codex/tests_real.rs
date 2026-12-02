//! A real Codex's app server, offline: its own settings folder without a sign-in, and a fake
//! provider on this computer's loopback that answers as the test's words ask. No account and no
//! model is reached. For checking a new Codex version.
//!
//! Run: `CODEX_REAL_PROGRAM=$(command -v codex) cargo test -p cm-daemon --features fake --lib
//! real_codex -- --ignored --nocapture`

use std::path::PathBuf;
use std::sync::Arc;

use cm_proto::{CrewProblem, HostAgentKind, TeamMemberRef};
use tokio::time::{Duration, Instant};

use super::super::testing::{Lab, Running, fresh, message};
use super::super::{End, Input, RunSpec, Start};
use super::{Fallbacks, run};

const PROVIDER: &str = r#"
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer
count = 0
class Handler(BaseHTTPRequestHandler):
    def log_message(self, *args): pass
    def do_GET(self):
        self.send_response(404); self.end_headers()
    def body(self, status, value):
        self.send_response(status); self.send_header('content-type', 'application/json'); self.end_headers()
        self.wfile.write(json.dumps(value).encode())
    def events(self, *events):
        self.send_response(200); self.send_header('content-type', 'text/event-stream'); self.end_headers()
        for event in events:
            self.wfile.write(('event: %s\ndata: %s\n\n' % (event['type'], json.dumps(event))).encode())
    def do_POST(self):
        global count
        count += 1
        asked = json.loads(self.rfile.read(int(self.headers['content-length'])))
        given = asked.get('input', [])
        users = [item for item in given if item.get('role') == 'user']
        last = json.dumps(users[-1]) if users else ''
        open(LAB + '/provider', 'a').write(json.dumps({'tier': asked.get('service_tier'), 'last': last}) + '\n')
        is_answered = given and given[-1].get('type') == 'function_call_output'
        done = {'type': 'response.completed', 'response': {'id': 'r%d' % count, 'usage': {'input_tokens': 1, 'input_tokens_details': None, 'output_tokens': 1, 'output_tokens_details': None, 'total_tokens': 2}}}
        created = {'type': 'response.created', 'response': {'id': 'r%d' % count}}
        if 'LIMIT' in last:
            return self.body(429, {'error': {'type': 'usage_limit_reached', 'message': 'reached', 'plan_type': 'pro', 'resets_at': int(time.time()) + 7200}})
        if 'FLAGGED' in last:
            return self.events(created, {'type': 'response.failed', 'response': {'id': 'r', 'error': {'code': 'cyber_policy', 'message': 'This content was flagged for possible cybersecurity risk'}}})
        if 'SIGNEDOUT' in last:
            return self.body(401, {'error': {'message': 'no'}})
        if 'WORK' in last and not is_answered:
            return self.events(created, {'type': 'response.output_item.done', 'item': {'type': 'function_call', 'call_id': 'c%d' % count, 'name': 'exec_command', 'arguments': json.dumps({'cmd': 'sleep 3; echo done'})}}, done)
        self.events(created, {'type': 'response.output_item.done', 'item': {'type': 'message', 'role': 'assistant', 'id': 'm%d' % count, 'content': [{'type': 'output_text', 'text': 'reply %d' % count}]}}, done)
server = ThreadingHTTPServer(('127.0.0.1', 0), Handler)
open(LAB + '/port.tmp', 'w').write(str(server.server_port))
os.rename(LAB + '/port.tmp', LAB + '/port')
server.serve_forever()
"#;

#[tokio::test]
#[ignore = "runs the Codex named in CODEX_REAL_PROGRAM, offline"]
async fn real_codex_app_server() {
    let program = PathBuf::from(std::env::var("CODEX_REAL_PROGRAM").unwrap());
    let lab = Lab::with(vec![
        ("CODEX_HOME", "LAB/codex"),
        ("HTTPS_PROXY", "http://127.0.0.1:9"),
        ("HTTP_PROXY", "http://127.0.0.1:9"),
        ("NO_PROXY", "127.0.0.1"),
    ]);
    let provider = lab.python("provider.py", PROVIDER);
    let mut provider =
        cm_platform::spawn_child(tokio::process::Command::new(provider).kill_on_drop(true))
            .unwrap();
    let port = lab.wrote("port").await;
    let home = lab.dir.path().join("codex");
    std::fs::create_dir(&home).unwrap();
    let config = format!(
        "model = \"gpt-5.2-codex\"\nmodel_provider = \"fake\"\ncheck_for_update_on_startup = false\n\
         cli_auth_credentials_store = \"file\"\n[analytics]\nenabled = false\n\
         [model_providers.fake]\nname = \"fake\"\nbase_url = \"http://127.0.0.1:{port}/v1\"\n\
         wire_api = \"responses\"\nrequest_max_retries = 0\nstream_max_retries = 0\n"
    );
    std::fs::write(home.join("config.toml"), config).unwrap();
    let agent = lab.agent(HostAgentKind::Codex, &program, None).await;
    let fallbacks: Arc<Fallbacks> = Arc::default();
    let begin_with = async |start: Start, tier: Option<&str>| {
        let host = Arc::new(lab.host());
        let found = host.agent(&agent).await.unwrap();
        let mut spec: RunSpec = lab.spec(TeamMemberRef::Agent(agent.clone()), start);
        spec.tier = tier.map(str::to_owned);
        let fallbacks = Arc::clone(&fallbacks);
        Running::start(move |input, output| async move {
            run(&host, &fallbacks, found, spec, input, output).await
        })
    };

    let begin = async |start: Start| begin_with(start, None).await;

    // A speed this model does not offer: Codex says so and leaves it out.
    for tier in ["ultrafast", "priority", "default", "no-such-tier"] {
        let mut run = begin_with(fresh("hello"), Some(tier)).await;
        assert!(
            run.turn_ended().await.unwrap().starts_with("reply"),
            "{tier}"
        );
        println!("{tier}: {:?}", lab.read("provider").lines().last());
    }
    let mut run = begin(fresh("hello")).await;
    let session = run.session().await;
    assert!(run.turn_ended().await.unwrap().starts_with("reply"));
    run.send(message("m1", "WORK"), false).await;
    run.delivered("m1").await;
    run.tool("Bash").await;
    run.send(message("m2", "steered"), false).await;
    run.delivered("m2").await;
    run.turn_ended().await;
    run.send(message("m3", "WORK again"), false).await;
    run.tool("Bash").await;
    run.send(message("m4", "instead"), true).await;
    run.delivered("m4").await;
    run.turn_ended().await;
    run.send(message("m5", "WORK once more"), false).await;
    run.tool("Bash").await;
    let deadline = Instant::now() + Duration::from_millis(100);
    run.input.send(Input::PauseSoon { deadline }).await.unwrap();
    assert_eq!(run.ended().await.0, End::Paused);

    let again = Start::Resume {
        session: session.clone(),
        message: Some(message("m6", "and on")),
    };
    let mut run = begin(again).await;
    assert_eq!(run.started().await, Some(session));
    run.delivered("m6").await;
    run.turn_ended().await;
    drop(run);
    for (word, expected) in [
        ("LIMIT", "Limit"),
        ("FLAGGED", "Refused"),
        ("SIGNEDOUT", "Unavailable"),
    ] {
        let (end, _) = begin(fresh(word)).await.ended().await;
        println!("{word}: {end:?}");
        assert!(format!("{end:?}").starts_with(expected), "{word}: {end:?}");
        match end {
            End::Limit { until, .. } => assert!(until.is_some()),
            End::Unavailable { problem, .. } => assert_eq!(problem, CrewProblem::SignedOut),
            _ => {}
        }
    }
    let gone = Start::Resume {
        session: "01a235a9-0000-7502-a2e1-e5c40098a081".into(),
        message: None,
    };
    let (end, _) = begin(gone).await.ended().await;
    assert!(matches!(end, End::ConversationGone { .. }), "{end:?}");
    assert!(fallbacks.is_live(&agent), "its app server ran all of it");
    let _ = provider.kill().await;
}
