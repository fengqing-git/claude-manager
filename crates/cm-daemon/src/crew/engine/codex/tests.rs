//! Codex over a fake `codex app-server` that speaks its protocol as 0.163.0 does, and the fall
//! back to `codex exec`.

mod commands;
mod sandbox;
mod tiers;
mod words;

use std::sync::Arc;
use std::time::Duration;

use cm_proto::{CrewActivityKind, CrewProblem, HostAgentKind, TeamMemberRef};
use serde_json::Value;
use tokio::time::Instant;

use super::super::testing::{Lab, Running, SESSION, fresh, is_delivered, message, resume};
use super::super::{End, Input, Output, RunSpec, Start};
use super::{Fallbacks, run};

/// What the fake does follows words of the turn's input. It records every request in `asked`.
const SERVER: &str = r#"
import queue, subprocess, threading
if sys.argv[1:2] != ['app-server']:
    open(LAB + '/execs', 'a').write(json.dumps(sys.argv[1:]) + '\n')
    text = sys.stdin.read()
    if os.path.exists(LAB + '/notier') and 'service_tier' in ' '.join(sys.argv):
        sys.stderr.write('Error loading configuration: unknown variant `ultrafast` in `service_tier`\n'); sys.exit(1)
    print(json.dumps({'type': 'thread.started', 'thread_id': '01a1d6aa-a4c0-72a2-b06f-ce07465de3e5'}))
    print(json.dumps({'type': 'item.completed', 'item': {'id': 'i', 'type': 'agent_message', 'text': 'exec answer'}}))
    print(json.dumps({'type': 'turn.completed', 'usage': {}}))
    sys.exit(0)
open(LAB + '/servers', 'a').write('started\n')
given = queue.Queue()
def read():
    for line in sys.stdin:
        given.put(json.loads(line))
    given.put(None)
threading.Thread(target=read, daemon=True).start()
def out(value):
    print(json.dumps(value), flush=True)
THREAD = '01a1d6aa-a4c0-72a2-b06f-ce07465de3e5'
turns = 0
def notice(method, **params):
    out({'method': method, 'params': {'threadId': THREAD, **params}})
def words(params):
    said = ' '.join(item.get('text', '') for item in params['input'])
    return said.removeprefix('由 Claude Manager 协作派出\n\n')
def item(value, done):
    notice('item/completed' if done else 'item/started', turnId='t%d' % turns, item=value)
def user(params):
    value = {'type': 'userMessage', 'id': 'u', 'clientId': params.get('clientUserMessageId'), 'content': params['input']}
    item(value, False); item(value, True)
def command(status, done):
    item({'type': 'commandExecution', 'id': 'c1', 'command': "/bin/zsh -lc 'cargo test'", 'status': status, 'aggregatedOutput': None, 'exitCode': None}, done)
terminals, begun = {}, 0
def says(id, done, status):
    turn, value = terminals[id]
    notice('item/completed' if done else 'item/started', turnId=turn, item={**value, 'status': status})
def runs(words):
    global begun
    begun += 1
    id = 'x%d' % begun
    value = {'type': 'commandExecution', 'id': id, 'command': "/bin/zsh -lc '%s'" % words, 'processId': str(7100 + begun), 'aggregatedOutput': None, 'exitCode': None}
    terminals[id] = ('t%d' % turns, value)
    says(id, False, 'inProgress')
def ends(id, status):
    says(id, True, status)
    del terminals[id]
def words_of(text):
    return {'type': 'agentMessage', 'id': 'a', 'text': text, 'phase': None, 'questions': None}
def speaks(text):
    item(words_of(text), False); item(words_of(text), True)
def complete(status, error=None):
    notice('turn/completed', turn={'id': 't%d' % turns, 'items': [], 'status': status, 'error': error, 'durationMs': 5})
def fail(message, info):
    complete('failed', {'message': message, 'codexErrorInfo': info, 'additionalDetails': None, 'misalignment': None})
def answer(text):
    item(words_of(text), True)
    complete('completed')
def pending():
    return None
running = None
while True:
    message = given.get()
    if message is None:
        break
    open(LAB + '/asked', 'a').write(json.dumps(message) + '\n')
    method, params, id = message.get('method'), message.get('params') or {}, message.get('id')
    if method == 'initialize':
        if os.path.exists(LAB + '/old'):
            sys.stderr.write("error: unrecognized subcommand 'app-server'\n"); sys.exit(2)
        is_experimental = params['capabilities']['experimentalApi']
        out({'id': id, 'result': {'userAgent': 'fake'}})
    elif method in ('thread/start', 'thread/resume'):
        if os.path.exists(LAB + '/nothread'):
            out({'id': id, 'error': {'code': -32600, 'message': open(LAB + '/nothread').read()}})
            continue
        if os.path.exists(LAB + '/notier-thread') and 'serviceTier' in params:
            out({'id': id, 'error': {'code': -32600, 'message': 'Invalid request: unknown service tier'}})
            continue
        effort = (params.get('config') or {}).get('model_reasoning_effort', 'medium')
        sandbox = 'workspaceWrite' if os.path.exists(LAB + '/restricted') else 'dangerFullAccess'
        if os.path.exists(LAB + '/external'):
            sandbox = 'externalSandbox'
        result = {'thread': {'id': THREAD}, 'model': 'gpt-x', 'reasoningEffort': effort, 'approvalPolicy': 'never', 'sandbox': {'type': sandbox}}
        if os.path.exists(LAB + '/nosandbox'):
            del result['sandbox']
        out({'id': id, 'result': result})
    elif method == 'turn/start':
        if os.path.exists(LAB + '/nopolicy') and 'sandboxPolicy' in params:
            out({'id': id, 'error': {'code': -32600, 'message': 'sandbox policy is not allowed here'}})
            continue
        turns += 1
        text = words(params)
        out({'id': id, 'result': {'turn': {'id': 't%d' % turns, 'status': 'inProgress'}}})
        notice('turn/started', turn={'id': 't%d' % turns})
        if 'UNREAD' in text:
            sys.exit(1)
        user(params)
        running = text
        if os.path.exists(LAB + '/notier') and 'serviceTier' in params:
            fail('{"error": {"message": "Unsupported service_tier: ultrafast"}}', 'badRequest')
            continue
        if 'FREED' in text:
            notice('thread/settings/updated', threadSettings={'sandboxPolicy': {'type': 'dangerFullAccess'}, 'approvalPolicy': 'never'})
        if 'OTHER' in text:
            out({'method': 'turn/completed', 'params': {'threadId': 'another', 'turn': {'id': 't%d' % turns, 'status': 'failed'}}})
        if 'LIMIT' in text:
            out({'method': 'account/rateLimits/updated', 'params': {'rateLimits': {'limitId': 'codex', 'primary': {'usedPercent': 100.0, 'windowDurationMins': 300, 'resetsAt': 1900000000}, 'secondary': None, 'rateLimitReachedType': 'rate_limit_reached'}}})
            fail('You’ve hit your usage limit.', 'usageLimitExceeded')
        elif 'FLAGGED' in text:
            fail('This content was flagged for possible cybersecurity risk', 'cyberPolicy')
        elif 'SIGNEDOUT' in text:
            fail('unexpected status 401 Unauthorized', {'httpConnectionFailed': {'httpStatusCode': 401}})
        elif 'OVERLOADED' in text:
            notice('error', turnId='t', willRetry=True, error={'message': 'Reconnecting... 1/5', 'codexErrorInfo': None})
            fail('Selected model is at capacity.', 'serverOverloaded')
        elif 'DIES' in text:
            sys.stderr.write('Segmentation fault\n'); sys.exit(139)
        elif 'HALF' in text:
            item(words_of(''), False)
            notice('item/agentMessage/delta', turnId='t%d' % turns, itemId='a', delta='It is')
        elif 'ECHOES' in text:
            if 'MUTE' not in text:
                speaks('answer to ' + text)
            notice('item/completed', turnId='t%d' % (turns - 1), item=words_of('CM-REPORT: succeeded'))
            complete('completed')
        elif 'MUTE' in text:
            if 'RUNS' in text:
                runs('git status'); ends('x%d' % begun, 'completed')
            complete('completed')
        elif 'WORK' in text:
            command('inProgress', False)
        elif 'RUNS' in text:
            runs('cargo test')
        elif 'SERVES' in text:
            runs('npm run dev'); speaks('It is up.'); runs('cargo test')
        elif 'HOSTS' in text:
            runs('npm run dev'); speaks('It is up.'); runs('git status'); ends('x2', 'completed')
        elif 'POLLS' in text:
            runs('cargo test'); speaks('It takes a while.'); runs('git status'); ends('x2', 'completed')
            notice('item/commandExecution/terminalInteraction', turnId='t%d' % turns, itemId='x1', processId='7101', stdin='')
        elif 'RAN' in text:
            runs('cargo test'); ends('x1', 'completed')
        elif 'SLEEPS' in text:
            child = subprocess.Popen(['/bin/sleep', '300'], start_new_session=True)
            open(LAB + '/pid.tmp', 'w').write(str(child.pid))
            os.rename(LAB + '/pid.tmp', LAB + '/pid')
            runs('sleep 300')
        elif 'ASK' in text:
            out({'id': 'r1', 'method': 'item/tool/requestUserInput', 'params': {'threadId': THREAD, 'turnId': 't', 'itemId': 'i', 'isBlocking': True, 'questions': [{'id': 'q1', 'header': 'H', 'question': 'Which one?', 'options': [{'label': 'A', 'description': ''}, {'label': 'B', 'description': ''}]}]}})
        elif 'APPROVE' in text:
            out({'id': 7, 'method': 'item/commandExecution/requestApproval', 'params': {'threadId': THREAD, 'command': 'ls'}})
        elif 'LEAVES' in text:
            answer('answer to ' + text); sys.stdout.flush(); sys.exit(0)
        else:
            answer('answer to ' + text)
            if 'LATER' in text:
                ends('x1', 'completed')
    elif method == 'turn/steer':
        if not running or 'WORK' not in running:
            out({'id': id, 'error': {'code': -32600, 'message': 'no active turn to steer'}})
            continue
        out({'id': id, 'result': {'turnId': params['expectedTurnId']}})
        text = words(params)
        if 'NEVER' in text:
            continue
        command('completed', True)
        user(params)
        answer('answer to ' + text)
    elif method == 'turn/interrupt':
        if running and 'DEAF' in running:
            continue
        out({'id': id, 'result': {}})
        complete('interrupted')
    elif method in ('thread/backgroundTerminals/list', 'thread/backgroundTerminals/terminate'):
        if os.path.exists(LAB + '/noterminals'):
            out({'id': id, 'error': {'code': -32600, 'message': 'Invalid request: unknown variant `%s`' % method}})
        elif not is_experimental:
            out({'id': id, 'error': {'code': -32600, 'message': method + ' requires experimentalApi capability'}})
        elif method.endswith('/list'):
            data = [{'itemId': key, 'processId': value['processId'], 'command': value['command'], 'cwd': '/r'} for key, (_, value) in terminals.items()]
            out({'id': id, 'result': {'data': data, 'nextCursor': None}})
        else:
            found = [key for key, (_, value) in terminals.items() if value['processId'] == params['processId']]
            out({'id': id, 'result': {'terminated': bool(found)}})
            for key in found:
                ends(key, 'failed')
    elif id == 'r1':
        answer('you said ' + message['result']['answers']['q1']['answers'][0])
    elif id == 7:
        answer('it was ' + message['result']['decision'])
"#;

struct Codex {
    lab: Lab,
    fallbacks: Arc<Fallbacks>,
    agent: String,
}

impl Codex {
    async fn new() -> Self {
        let lab = Lab::new();
        let program = lab.python("codex", SERVER);
        let agent = lab
            .agent(HostAgentKind::Codex, &program, Some("codex 9.9.9"))
            .await;
        Self {
            lab,
            fallbacks: Arc::default(),
            agent,
        }
    }

    fn spec(&self, start: Start) -> RunSpec {
        self.lab
            .spec(TeamMemberRef::Agent(self.agent.clone()), start)
    }

    async fn start(&self, spec: RunSpec) -> Running {
        let host = Arc::new(self.lab.host());
        let agent = host.agent(&self.agent).await.unwrap();
        let fallbacks = Arc::clone(&self.fallbacks);
        Running::start(move |input, output| async move {
            run(&host, &fallbacks, agent, spec, input, output).await
        })
    }

    async fn fresh(&self, prompt: &str) -> Running {
        self.start(self.spec(fresh(prompt))).await
    }

    fn asked(&self, method: &str) -> Vec<Value> {
        self.lab
            .read("asked")
            .lines()
            .map(|line| serde_json::from_str::<Value>(line).unwrap())
            .filter(|asked| asked["method"] == method)
            .collect()
    }

    /// The first request of `method`, once the fake has taken one: it may still be on its way
    /// when the run says what led to it.
    async fn took(&self, method: &str) -> Value {
        let deadline = Instant::now() + Duration::from_secs(30);
        loop {
            if let Some(asked) = self.asked(method).into_iter().next() {
                return asked;
            }
            assert!(Instant::now() < deadline, "it never took {method}");
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
    }
}

#[tokio::test]
async fn a_thread_starts_with_full_access_its_tools_and_what_its_card_chose() {
    let codex = Codex::new().await;
    let mut spec = codex.spec(fresh("Do it"));
    spec.model = Some("gpt-y".into());
    spec.effort = Some("high".into());
    spec.tier = Some("priority".into());
    let mut run = codex.start(spec).await;
    assert_eq!(run.session().await, SESSION);
    assert_eq!(run.turn_ended().await.as_deref(), Some("answer to Do it"));
    assert_eq!(said_effort(&mut run).await.as_deref(), Some("high"));
    // Named once it has the first message; stopped at once, the program may not read that.
    let named = codex.took("thread/name/set").await;
    run.input.send(Input::Stop).await.unwrap();
    assert_eq!(run.ended().await.0, End::Stopped);

    let start = codex.asked("thread/start").remove(0);
    let params = &start["params"];
    assert_eq!(params["approvalPolicy"], "never");
    assert_eq!(params["sandbox"], "danger-full-access");
    assert_eq!(params["developerInstructions"], "You are a member.");
    assert_eq!(params["model"], "gpt-y");
    assert_eq!(params["serviceTier"], "priority");
    assert_eq!(params["config"]["model_reasoning_effort"], "high");
    let server = &params["config"]["mcp_servers.task"];
    assert!(server["command"].as_str().unwrap().ends_with("cm"));
    assert_eq!(server["args"][1], "t4k2az");
    assert!(
        !codex.lab.read("asked").contains("serviceTier\": null"),
        "never overridden without one"
    );
    // Both say where the conversation came from, in the person's own Codex app too.
    assert_eq!(named["params"]["threadId"], SESSION);
    assert_eq!(
        named["params"]["name"],
        "[Claude Manager 协作] Fix the login"
    );
    let turn = codex.asked("turn/start").remove(0);
    assert_eq!(
        turn["params"]["input"][0]["text"],
        "由 Claude Manager 协作派出\n\nDo it"
    );
    assert_eq!(turn["params"]["approvalPolicy"], "never");
    assert_eq!(turn["params"]["sandboxPolicy"]["type"], "dangerFullAccess");
    let mut plain = codex.fresh("Do it").await;
    plain.turn_ended().await;
    let bare = codex.asked("thread/start").remove(1);
    assert!(bare["params"].get("serviceTier").is_none() && bare["params"].get("model").is_none());
    assert_eq!(
        said_effort(&mut plain).await.as_deref(),
        Some("medium"),
        "the one Codex chose itself"
    );
}

/// The effort the run said its thread has.
async fn said_effort(run: &mut Running) -> Option<String> {
    match run
        .until("its effort", |output| {
            matches!(output, Output::Settings { .. })
        })
        .await
    {
        Output::Settings { effort, .. } => effort,
        _ => unreachable!(),
    }
}

#[tokio::test]
async fn a_run_taken_up_resumes_the_thread() {
    let codex = Codex::new().await;
    let mut run = codex.start(codex.spec(resume(None))).await;
    assert_eq!(
        run.turn_ended().await.as_deref(),
        Some("answer to Continue where you left off.")
    );
    run.send(message("m1", "and this"), false).await;
    run.delivered("m1").await;
    assert_eq!(
        run.turn_ended().await.as_deref(),
        Some("answer to and this")
    );
    let resumed = codex.asked("thread/resume").remove(0);
    assert_eq!(resumed["params"]["threadId"], SESSION);
    assert_eq!(codex.asked("turn/start").len(), 2);
}

#[tokio::test]
async fn a_message_steers_the_turn_under_way() {
    let codex = Codex::new().await;
    let mut run = codex.fresh("WORK OTHER").await;
    run.until("the command", |output| {
        matches!(output, Output::Activity { kind: CrewActivityKind::Command, text: Some(text) } if text == "cargo test")
    })
    .await;
    run.send(message("m1", "also this"), false).await;
    run.delivered("m1").await;
    assert_eq!(
        run.turn_ended().await.as_deref(),
        Some("answer to also this")
    );
    assert_eq!(codex.asked("turn/start").len(), 1, "one turn");
    assert_eq!(
        codex.asked("turn/steer")[0]["params"]["expectedTurnId"],
        "t1"
    );
}

#[tokio::test]
async fn an_interrupt_ends_the_turn_and_the_message_begins_the_next() {
    let codex = Codex::new().await;
    let mut run = codex.fresh("WORK").await;
    run.tool("Bash").await;
    // Taken by the server but never said to be in the thread: it is not lost.
    run.send(message("m1", "NEVER seen"), false).await;
    run.send(message("m2", "now"), true).await;
    run.delivered("m1").await;
    run.turn_ended().await;
    run.delivered("m2").await;
    assert_eq!(codex.lab.read("servers").lines().count(), 1);
    run.input.send(Input::Stop).await.unwrap();
    assert_eq!(run.ended().await.0, End::Stopped);
}

#[tokio::test]
async fn a_turn_that_will_not_stop_goes_on_in_another_server() {
    let codex = Codex::new().await;
    let mut run = codex.fresh("WORK DEAF").await;
    run.tool("Bash").await;
    tokio::time::pause();
    run.send(message("m1", "hello"), true).await;
    tokio::time::sleep(Duration::from_secs(16)).await;
    tokio::time::resume();
    run.delivered("m1").await;
    assert_eq!(run.turn_ended().await.as_deref(), Some("answer to hello"));
    assert_eq!(codex.lab.read("servers").lines().count(), 2);
}

#[tokio::test]
async fn a_pause_waits_for_the_step_under_way_until_its_deadline() {
    let codex = Codex::new().await;
    let mut run = codex.fresh("WORK").await;
    run.tool("Bash").await;
    let deadline = Instant::now() + Duration::from_millis(300);
    run.input.send(Input::PauseSoon { deadline }).await.unwrap();
    run.send(message("m1", "while pausing"), false).await;
    let (end, rest) = run.ended().await;
    assert_eq!(end, End::Paused);
    assert!(!is_delivered(&rest, "m1"));
    assert_eq!(codex.asked("turn/interrupt").len(), 1);
}

#[tokio::test]
async fn a_request_for_input_is_a_question_the_next_message_answers() {
    let codex = Codex::new().await;
    let mut run = codex.fresh("ASK").await;
    let asked = run
        .until("a question", |output| {
            matches!(output, Output::Asked { .. })
        })
        .await;
    let Output::Asked { text, options, .. } = asked else {
        unreachable!();
    };
    assert_eq!((text.as_str(), options.len()), ("Which one?", 2));
    run.send(message("m1", "B"), false).await;
    run.delivered("m1").await;
    assert_eq!(run.turn_ended().await.as_deref(), Some("you said B"));
    run.send(message("m2", "APPROVE"), false).await;
    assert_eq!(run.turn_ended().await.as_deref(), Some("it was accept"));
}

#[tokio::test]
async fn failures_say_what_they_are() {
    let codex = Codex::new().await;
    for (word, expected) in [
        ("LIMIT", "Limit"),
        ("FLAGGED", "Refused"),
        ("SIGNEDOUT", "Unavailable"),
        ("OVERLOADED", "Transient"),
        ("DIES", "Exited"),
    ] {
        let (end, rest) = codex.fresh(word).await.ended().await;
        assert!(format!("{end:?}").starts_with(expected), "{word}: {end:?}");
        match end {
            End::Limit { until, .. } => {
                assert_eq!(
                    until.unwrap().as_second(),
                    1_900_000_000,
                    "its window's reset"
                );
                assert!(rest.iter().any(|output| matches!(output, Output::Quota(_))));
            }
            End::Unavailable { problem, .. } => assert_eq!(problem, CrewProblem::SignedOut),
            End::Transient { .. } => assert!(rest.iter().any(|output| matches!(
                output,
                Output::Activity {
                    kind: CrewActivityKind::Retrying,
                    ..
                }
            ))),
            _ => {}
        }
    }
}

#[tokio::test]
async fn a_server_that_left_between_turns_is_followed_by_another() {
    let codex = Codex::new().await;
    let mut run = codex.fresh("LEAVES").await;
    run.turn_ended().await;
    tokio::time::sleep(Duration::from_millis(200)).await;
    run.send(message("m1", "more"), false).await;
    run.delivered("m1").await;
    assert_eq!(run.turn_ended().await.as_deref(), Some("answer to more"));
    assert_eq!(codex.lab.read("servers").lines().count(), 2);
}

#[tokio::test]
async fn a_codex_without_an_app_server_runs_by_exec_from_then_on() {
    let codex = Codex::new().await;
    std::fs::write(codex.lab.dir.path().join("old"), "").unwrap();
    let mut run = codex.fresh("Do it").await;
    assert_eq!(run.turn_ended().await.as_deref(), Some("exec answer"));
    run.input.send(Input::Stop).await.unwrap();
    assert_eq!(run.ended().await.0, End::Stopped);
    assert!(!codex.fallbacks.is_live(&codex.agent));
    let mut run = codex.fresh("Do it").await;
    run.turn_ended().await;
    drop(run);
    assert_eq!(codex.lab.read("servers").lines().count(), 1, "remembered");

    // Another version of the program is tried again.
    std::fs::remove_file(codex.lab.dir.path().join("old")).unwrap();
    codex.lab.python("codex", &format!("{SERVER}\n# newer\n"));
    let mut run = codex.fresh("Do it").await;
    assert_eq!(run.turn_ended().await.as_deref(), Some("answer to Do it"));
    assert!(codex.fallbacks.is_live(&codex.agent));
}

#[tokio::test]
async fn a_thread_that_is_refused_runs_by_exec_this_once_unless_it_says_why() {
    let codex = Codex::new().await;
    let refused = codex.lab.dir.path().join("nothread");
    std::fs::write(&refused, "Invalid request: bad config").unwrap();
    let mut run = codex.fresh("Do it").await;
    assert_eq!(run.turn_ended().await.as_deref(), Some("exec answer"));
    drop(run);
    assert!(codex.fallbacks.is_live(&codex.agent));
    std::fs::write(
        &refused,
        format!("no rollout found for thread id {SESSION}"),
    )
    .unwrap();
    let (end, _) = codex.start(codex.spec(resume(None))).await.ended().await;
    assert!(matches!(end, End::ConversationGone { .. }), "{end:?}");
}

#[tokio::test]
async fn a_thread_another_window_writes_is_neither_run_by_exec_nor_tried_again() {
    let codex = Codex::new().await;
    std::fs::write(
        codex.lab.dir.path().join("nothread"),
        format!("thread {SESSION} already has an active writer"),
    )
    .unwrap();
    let (end, _) = codex.start(codex.spec(resume(None))).await.ended().await;
    assert!(
        matches!(&end, End::Exited { detail } if detail.contains("active writer")),
        "{end:?}"
    );
    assert!(codex.lab.read("execs").is_empty());
    assert!(codex.fallbacks.is_live(&codex.agent));
}

#[tokio::test]
async fn messages_in_the_prompt_are_read_once_the_thread_has_it() {
    let codex = Codex::new().await;
    let carrying = |prompt: &str| {
        let mut spec = codex.spec(fresh(prompt));
        spec.carried = vec!["m1".into(), "m2".into()];
        spec
    };
    let mut run = codex.start(carrying("UNREAD")).await;
    run.started().await;
    let (_, rest) = run.ended().await;
    assert!(!is_delivered(&rest, "m1") && !is_delivered(&rest, "m2"));
    assert!(
        !rest
            .iter()
            .any(|output| matches!(output, Output::Session(_))),
        "nothing to resume"
    );
    let mut run = codex.start(carrying("WORK")).await;
    run.delivered("m1").await;
    run.delivered("m2").await;
    run.input.send(Input::Stop).await.unwrap();
    assert_eq!(run.ended().await.0, End::Stopped);
    // Run by `codex exec`, too.
    std::fs::write(codex.lab.dir.path().join("old"), "").unwrap();
    let mut run = codex.start(carrying("Do it")).await;
    run.delivered("m1").await;
    run.delivered("m2").await;
}
