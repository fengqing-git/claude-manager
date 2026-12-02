//! Claude Code on this computer, as a fake that speaks its stream-json: one program for the
//! whole run, reading messages as it works.

use std::time::Duration;

use cm_proto::{CrewActivityKind, CrewProblem, HostAgentKind};
use tokio::time::Instant;

use super::super::testing::{Lab, SESSION, fresh, is_delivered, message, resume};
use super::super::{End, Input, Output};
use super::tests::{started, started_carrying};

const CLAUDE: &str = r#"
import queue, threading
open(LAB + '/calls', 'a').write(json.dumps(sys.argv[1:]) + '\n')
given = queue.Queue()
def read():
    for line in sys.stdin:
        given.put(json.loads(line))
    given.put(None)
threading.Thread(target=read, daemon=True).start()
def out(value):
    print(json.dumps(value), flush=True)
def words(message):
    return ''.join(block.get('text', '') for block in message['message']['content'])
def replay(message):
    out({**message, 'isReplay': True})
def result(text, is_error=False):
    out({'type': 'result', 'subtype': 'success', 'is_error': is_error, 'result': text})
out({'type': 'system', 'subtype': 'init', 'session_id': '01a1d6aa-a4c0-72a2-b06f-ce07465de3e5', 'model': 'claude-x', 'tools': []})
while True:
    message = given.get()
    if message is None:
        break
    if message['type'] != 'user':
        continue
    text = words(message)
    if 'UNREAD' in text:
        sys.exit(1)
    if 'GONE' in text:
        sys.stderr.write('No conversation found with session ID: x\n'); sys.exit(1)
    replay(message)
    open(LAB + '/texts', 'a').write(json.dumps(text) + '\n')
    for word, said in [
        ('LIMIT', '5-hour limit reached ∙ resets 7pm (Asia/Taipei)'),
        ('FLAGGED', 'API Error: Claude Code is unable to respond to this request, which appears to violate our Usage Policy'),
        ('SIGNEDOUT', 'Invalid API key · Please run /login'),
        ('VERSION', 'Claude Code 2.1.332 is newer than the maximum version (2.1.300) allowed by your organization.'),
        ('OVERLOADED', 'API Error: 529 Overloaded'),
    ]:
        if word in text:
            result(said, True)
            sys.exit(1)
    if 'DIES' in text:
        sys.stderr.write('Killed\n'); sys.exit(137)
    if 'QUOTA' in text:
        out({'type': 'rate_limit_event', 'rate_limit_info': {'status': 'allowed_warning', 'resetsAt': 1800003600, 'rateLimitType': 'five_hour', 'utilization': 0.9}})
    if 'WORK' in text:
        out({'type': 'assistant', 'message': {'content': [{'type': 'tool_use', 'id': 'toolu_1', 'name': 'Bash', 'input': {'command': 'cargo test'}}]}})
        heard = None
        while True:
            try:
                heard = given.get(timeout=30)
            except queue.Empty:
                break
            if heard is None or heard['type'] == 'control_request':
                break
            # Read at the next step, as Claude Code does.
            replay(heard)
            if 'GO' in words(heard):
                out({'type': 'user', 'message': {'content': [{'type': 'tool_result', 'tool_use_id': 'toolu_1', 'content': 'ok'}]}})
                break
        if heard and heard['type'] == 'control_request':
            if 'DEAF' in text:
                time.sleep(60)
            out({'type': 'control_response', 'response': {'subtype': 'success', 'request_id': heard['request_id']}})
            out({'type': 'result', 'subtype': 'error_during_execution', 'is_error': True, 'result': ''})
            continue
    result('answer to ' + text)
"#;

#[tokio::test]
async fn one_program_stays_up_across_turns_and_takes_messages_as_it_works() {
    let lab = Lab::new();
    let program = lab.python("claude", CLAUDE);
    let mut run = started(&lab, HostAgentKind::ClaudeCode, &program, fresh("WORK")).await;
    assert_eq!(run.session().await, SESSION);
    run.until("the command", |output| {
        matches!(output, Output::Activity { kind: CrewActivityKind::Command, text: Some(text) } if text == "cargo test")
    })
    .await;
    run.send(message("m1", "GO on"), false).await;
    run.delivered("m1").await;
    assert_eq!(run.turn_ended().await.as_deref(), Some("answer to WORK"));
    run.send(message("m2", "QUOTA now"), false).await;
    run.delivered("m2").await;
    run.until(
        "its quota",
        |output| matches!(output, Output::Quota(windows) if windows[0].used_percent == Some(90)),
    )
    .await;
    assert_eq!(
        run.turn_ended().await.as_deref(),
        Some("answer to QUOTA now")
    );
    run.input.send(Input::Stop).await.unwrap();
    assert_eq!(run.ended().await.0, End::Stopped);
    let calls = lab.read("calls");
    assert_eq!(calls.lines().count(), 1, "one program");
    for part in [
        "--append-system-prompt",
        "You are a member.",
        "--mcp-config",
        "k0123456789ab",
    ] {
        assert!(calls.contains(part), "{part}");
    }
}

#[tokio::test]
async fn an_interrupt_ends_the_turn_and_the_message_begins_the_next() {
    let lab = Lab::new();
    let program = lab.python("claude", CLAUDE);
    let mut run = started(&lab, HostAgentKind::ClaudeCode, &program, fresh("WORK")).await;
    run.tool("Bash").await;
    run.send(message("m1", "this instead"), true).await;
    run.delivered("m1").await;
    assert_eq!(
        run.turn_ended().await.as_deref(),
        Some("answer to this instead")
    );
    run.input.send(Input::Stop).await.unwrap();
    let (end, rest) = run.ended().await;
    assert_eq!(end, End::Stopped);
    assert!(
        !rest
            .iter()
            .any(|output| matches!(output, Output::TurnEnded { .. }))
    );
    assert_eq!(lab.read("calls").lines().count(), 1, "the same program");
}

#[tokio::test]
async fn a_pause_and_a_resume() {
    let lab = Lab::new();
    let program = lab.python("claude", CLAUDE);
    let mut run = started(&lab, HostAgentKind::ClaudeCode, &program, fresh("WORK")).await;
    run.tool("Bash").await;
    let deadline = Instant::now() + Duration::from_millis(200);
    run.input.send(Input::PauseSoon { deadline }).await.unwrap();
    assert_eq!(run.ended().await.0, End::Paused);

    let mut run = started(&lab, HostAgentKind::ClaudeCode, &program, resume(None)).await;
    assert_eq!(
        run.turn_ended().await.as_deref(),
        Some("answer to Continue where you left off.")
    );
    drop(run);
    assert!(
        lab.read("calls")
            .lines()
            .nth(1)
            .unwrap()
            .contains("--resume")
    );
}

#[tokio::test]
async fn a_claude_that_will_not_stop_is_ended_and_resumed() {
    let lab = Lab::new();
    let program = lab.python("claude", CLAUDE);
    let mut run = started(
        &lab,
        HostAgentKind::ClaudeCode,
        &program,
        fresh("WORK DEAF"),
    )
    .await;
    run.tool("Bash").await;
    tokio::time::pause();
    run.send(message("m1", "hello"), true).await;
    tokio::time::advance(Duration::from_secs(11)).await;
    tokio::time::resume();
    run.delivered("m1").await;
    assert_eq!(run.turn_ended().await.as_deref(), Some("answer to hello"));
    drop(run);
    assert_eq!(lab.read("calls").lines().count(), 2);
}

#[tokio::test]
async fn what_it_did_not_read_before_an_interrupt_is_read_after_it() {
    let lab = Lab::new();
    let program = lab.python("claude", CLAUDE);
    let mut run = started(
        &lab,
        HostAgentKind::ClaudeCode,
        &program,
        fresh("WORK DEAF"),
    )
    .await;
    run.tool("Bash").await;
    tokio::time::pause();
    // The interrupt is never answered: the program is ended with a message unread.
    run.send(message("m1", "first"), true).await;
    run.send(message("m2", "second"), false).await;
    tokio::time::advance(Duration::from_secs(11)).await;
    tokio::time::resume();
    run.delivered("m1").await;
    run.delivered("m2").await;
    assert_eq!(
        run.turn_ended().await.as_deref(),
        Some("answer to first\n\nsecond")
    );
}

#[tokio::test]
async fn failures_say_what_they_are() {
    let lab = Lab::new();
    let program = lab.python("claude", CLAUDE);
    for (word, expected) in [
        ("LIMIT", "Limit"),
        ("FLAGGED", "Refused"),
        ("SIGNEDOUT", "Unavailable"),
        ("VERSION", "Unavailable"),
        ("OVERLOADED", "Transient"),
        ("DIES", "Exited"),
    ] {
        let run = started(&lab, HostAgentKind::ClaudeCode, &program, fresh(word)).await;
        let (end, _) = run.ended().await;
        assert!(format!("{end:?}").starts_with(expected), "{word}: {end:?}");
        if word == "VERSION" {
            assert!(matches!(
                end,
                End::Unavailable {
                    problem: CrewProblem::VersionNotAllowed,
                    ..
                }
            ));
        }
    }
}

#[tokio::test]
async fn a_message_it_never_read_is_not_said_to_be_read() {
    let lab = Lab::new();
    let program = lab.python("claude", CLAUDE);
    let mut run = started(&lab, HostAgentKind::ClaudeCode, &program, fresh("Do it")).await;
    run.turn_ended().await;
    run.send(message("m1", "DIES"), false).await;
    run.delivered("m1").await;
    let (end, rest) = run.ended().await;
    assert!(matches!(end, End::Exited { .. }), "{end:?}");
    assert!(!is_delivered(&rest, "m2"));
}

#[tokio::test]
async fn messages_in_the_prompt_are_read_once_it_took_it() {
    let lab = Lab::new();
    let program = lab.python("claude", CLAUDE);
    let kind = HostAgentKind::ClaudeCode;
    let mut run = started_carrying(&lab, kind, &program, "UNREAD").await;
    run.started().await;
    let (_, rest) = run.ended().await;
    assert!(!is_delivered(&rest, "m1"));
    let mut run = started_carrying(&lab, kind, &program, "WORK").await;
    run.delivered("m1").await;
}

#[tokio::test]
async fn a_conversation_that_is_gone_says_so() {
    let lab = Lab::new();
    let program = lab.python("claude", CLAUDE);
    let start = resume(Some(message("m1", "GONE")));
    let run = started(&lab, HostAgentKind::ClaudeCode, &program, start).await;
    let (end, rest) = run.ended().await;
    assert!(matches!(end, End::ConversationGone { .. }), "{end:?}");
    assert!(!is_delivered(&rest, "m1"));
}

#[tokio::test]
async fn words_that_look_like_a_command_are_words() {
    let lab = Lab::new();
    let program = lab.python("claude", CLAUDE);
    let start = fresh("/login is broken");
    let mut run = started(&lab, HostAgentKind::ClaudeCode, &program, start).await;
    let answer = run.turn_ended().await;
    assert_eq!(
        answer.as_deref(),
        Some("answer to [Claude Manager] /login is broken")
    );
    run.send(message("m1", "/clear"), false).await;
    run.delivered("m1").await;
    assert_eq!(
        run.turn_ended().await.as_deref(),
        Some("answer to [Claude Manager] /clear")
    );
}
