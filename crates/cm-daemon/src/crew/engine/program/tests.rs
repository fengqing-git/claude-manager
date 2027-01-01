//! Programs that end after each turn, as fakes that print what Codex `exec`, Gemini and
//! Antigravity print, and custom programs.

use std::sync::Arc;
use std::time::Duration;

use cm_proto::{CrewProblem, HostAgentKind, TeamMemberRef, TeamOutputStream};
use tokio::time::Instant;

use super::super::host::Host;
use super::super::testing::{Lab, Running, SESSION, fresh, is_delivered, message, resume};
use super::super::{End, Input, Output, RunSpec};
use crate::team::agents::Agent;

pub(super) fn begin(lab: &Lab, agent: &Agent, spec: RunSpec) -> Running {
    let host = Arc::new(lab.host());
    let agent = agent.clone();
    Running::start(move |input, output| async move {
        let host: Arc<Host> = host;
        super::run(&host, agent, spec, input, output).await
    })
}

pub(super) async fn started(
    lab: &Lab,
    kind: HostAgentKind,
    program: &std::path::Path,
    start: super::super::Start,
) -> Running {
    let id = lab.agent(kind, program, None).await;
    let agent = lab.host().agent(&id).await.unwrap();
    let spec = lab.spec(TeamMemberRef::Agent(id), start);
    begin(lab, &agent, spec)
}

/// A fresh run whose prompt carries message `m1`.
pub(super) async fn started_carrying(
    lab: &Lab,
    kind: HostAgentKind,
    program: &std::path::Path,
    prompt: &str,
) -> Running {
    let id = lab.agent(kind, program, None).await;
    let agent = lab.host().agent(&id).await.unwrap();
    let mut spec = lab.spec(TeamMemberRef::Agent(id), fresh(prompt));
    spec.carried = vec!["m1".into()];
    begin(lab, &agent, spec)
}

/// A fake `codex exec`: it records how it was called, then does what its input names.
const CODEX: &str = r#"
with open(LAB + '/calls', 'a') as calls:
    calls.write(json.dumps({'args': sys.argv[1:], 'cwd': os.getcwd(), 'name': os.environ.get('GIT_AUTHOR_NAME')}) + '\n')
text = sys.stdin.read()
with open(LAB + '/texts', 'a') as texts:
    texts.write(json.dumps(text) + '\n')
def out(value):
    print(json.dumps(value), flush=True)
if 'NOSTART' in text:
    sys.stderr.write('dyld: missing library\n')
    sys.exit(134)
out({'type': 'thread.started', 'thread_id': '01a1d6aa-a4c0-72a2-b06f-ce07465de3e5'})
out({'type': 'turn.started'})
if 'SLOW' in text:
    out({'type': 'item.started', 'item': {'id': 'i1', 'type': 'command_execution', 'command': "/bin/zsh -lc 'sleep 60'", 'status': 'in_progress'}})
    open(LAB + '/slow', 'w').close()
    if 'UNTIL' in text:
        while not os.path.exists(LAB + '/go'):
            time.sleep(0.01)
        out({'type': 'item.completed', 'item': {'id': 'i1', 'type': 'command_execution', 'command': 'sleep 60', 'exit_code': 0, 'status': 'completed', 'aggregated_output': ''}})
    time.sleep(60)
for word, said in [
    ('LIMIT', "You've hit your usage limit. Upgrade to Pro or try again in 2 days 3 hours."),
    ('FLAGGED', 'This content was flagged for possible cybersecurity risk'),
    ('SIGNEDOUT', 'Your access token could not be refreshed because you have since logged out or signed in to another account. Please sign in again.'),
    ('OVERLOADED', 'Selected model is at capacity. Please try a different model.'),
]:
    if word in text:
        out({'type': 'turn.failed', 'error': {'message': said}})
        sys.exit(1)
if 'DIES' in text:
    sys.stderr.write('Segmentation fault\n')
    sys.exit(139)
out({'type': 'item.completed', 'item': {'id': 'i2', 'type': 'agent_message', 'text': 'answer to ' + text.strip().splitlines()[-1]}})
out({'type': 'turn.completed', 'usage': {'input_tokens': 1, 'output_tokens': 1}})
"#;

#[tokio::test]
async fn a_turn_ends_and_the_next_message_resumes_the_conversation() {
    let lab = Lab::new();
    let program = lab.python("codex", CODEX);
    let mut run = started(&lab, HostAgentKind::Codex, &program, fresh("Do it")).await;
    assert_eq!(run.session().await, SESSION);
    assert_eq!(run.turn_ended().await.as_deref(), Some("answer to Do it"));
    run.send(message("m1", "and this"), false).await;
    run.delivered("m1").await;
    assert_eq!(
        run.turn_ended().await.as_deref(),
        Some("answer to and this")
    );
    run.input.send(Input::Stop).await.unwrap();
    let (end, _) = run.ended().await;
    assert_eq!(end, End::Stopped);

    let calls: Vec<serde_json::Value> = lab
        .read("calls")
        .lines()
        .map(|line| serde_json::from_str(line).unwrap())
        .collect();
    assert_eq!(calls.len(), 2);
    assert!(calls[0]["cwd"].as_str().unwrap().ends_with("worktree"));
    assert_eq!(calls[0]["name"], "Fake");
    let args = calls[0]["args"].to_string();
    assert!(
        args.contains("mcp_servers.task.args=['team-task','t4k2az','k0123456789ab']"),
        "{args}"
    );
    let resumed = calls[1]["args"].to_string();
    assert!(resumed.starts_with("[\"exec\",\"resume\"") && resumed.contains(SESSION));
    let texts: Vec<String> = lab
        .read("texts")
        .lines()
        .map(|line| serde_json::from_str(line).unwrap())
        .collect();
    assert!(
        texts[0].starts_with("由 Claude Manager 协作派出\n\n"),
        "{}",
        texts[0]
    );
    assert!(texts[0].contains("You are a member."));
    assert!(!texts[1].contains("You are a member."));
    assert!(!texts[1].contains("由 Claude Manager 协作派出"));
}

#[tokio::test]
async fn a_run_taken_up_says_its_instructions_again_with_the_tier_of_its_card() {
    let lab = Lab::new();
    let program = lab.python("codex", CODEX);
    let id = lab.agent(HostAgentKind::Codex, &program, None).await;
    let agent = lab.host().agent(&id).await.unwrap();
    let mut spec = lab.spec(
        TeamMemberRef::Agent(id),
        resume(Some(message("m1", "go on"))),
    );
    spec.tier = Some("priority".into());
    spec.model = Some("gpt-x".into());
    let mut run = begin(&lab, &agent, spec);
    run.delivered("m1").await;
    run.turn_ended().await;
    drop(run.input);
    let calls = lab.read("calls");
    assert!(calls.contains("service_tier=\\\"priority\\\"") && calls.contains("gpt-x"));
    let text = lab.read("texts");
    assert!(text.contains("You are a member.") && text.contains("go on"));
}

#[tokio::test]
async fn a_message_waits_for_the_turns_end_or_interrupts_it() {
    let lab = Lab::new();
    let program = lab.python("codex", CODEX);
    let mut run = started(&lab, HostAgentKind::Codex, &program, fresh("SLOW")).await;
    run.started().await;
    run.tool("Bash").await;
    run.send(message("m1", "later"), false).await;
    run.send(message("m2", "now"), true).await;
    run.delivered("m1").await;
    run.delivered("m2").await;
    assert_eq!(run.turn_ended().await.as_deref(), Some("answer to now"));
    run.input.send(Input::Stop).await.unwrap();
    assert_eq!(run.ended().await.0, End::Stopped);
    let last = lab.read("texts").lines().last().unwrap().to_owned();
    assert!(last.contains("later\\n\\nnow"), "{last}");
}

#[tokio::test]
async fn a_pause_waits_for_the_step_under_way() {
    let lab = Lab::new();
    let program = lab.python("codex", CODEX);
    let mut run = started(&lab, HostAgentKind::Codex, &program, fresh("SLOW UNTIL")).await;
    run.tool("Bash").await;
    let deadline = Instant::now() + Duration::from_secs(600);
    run.input.send(Input::PauseSoon { deadline }).await.unwrap();
    run.send(message("m1", "while pausing"), false).await;
    tokio::time::sleep(Duration::from_millis(300)).await;
    std::fs::write(lab.dir.path().join("go"), "").unwrap();
    let (end, rest) = run.ended().await;
    assert_eq!(end, End::Paused);
    assert!(!is_delivered(&rest, "m1"), "it goes with the next start");
}

#[tokio::test]
async fn a_pause_cuts_the_step_short_at_its_deadline_and_a_stop_at_once() {
    let lab = Lab::new();
    let program = lab.python("codex", CODEX);
    let mut run = started(&lab, HostAgentKind::Codex, &program, fresh("SLOW")).await;
    run.tool("Bash").await;
    let deadline = Instant::now() + Duration::from_millis(200);
    run.input.send(Input::PauseSoon { deadline }).await.unwrap();
    assert_eq!(run.ended().await.0, End::Paused);

    let mut run = started(&lab, HostAgentKind::Codex, &program, fresh("SLOW")).await;
    run.tool("Bash").await;
    run.input.send(Input::Stop).await.unwrap();
    assert_eq!(run.ended().await.0, End::Stopped);

    let mut run = started(&lab, HostAgentKind::Codex, &program, fresh("Do it")).await;
    run.turn_ended().await;
    run.input.send(Input::PauseSoon { deadline }).await.unwrap();
    assert_eq!(run.ended().await.0, End::Paused, "between turns, at once");
}

#[tokio::test]
async fn failures_say_what_they_are() {
    let lab = Lab::new();
    let program = lab.python("codex", CODEX);
    for (word, expected) in [
        ("LIMIT", "Limit"),
        ("FLAGGED", "Refused"),
        ("SIGNEDOUT", "Unavailable"),
        ("OVERLOADED", "Transient"),
        ("DIES", "Exited"),
        ("NOSTART", "CannotStart"),
    ] {
        let run = started(&lab, HostAgentKind::Codex, &program, fresh(word)).await;
        let (end, _) = run.ended().await;
        assert!(format!("{end:?}").starts_with(expected), "{word}: {end:?}");
        match end {
            End::Limit { until, .. } => assert!(until.is_some()),
            End::Unavailable { problem, .. } => assert_eq!(problem, CrewProblem::SignedOut),
            _ => {}
        }
    }
}

#[tokio::test]
async fn a_program_that_is_not_there_cannot_run() {
    let lab = Lab::new();
    let id = lab
        .agent(HostAgentKind::Codex, &lab.dir.path().join("gone"), None)
        .await;
    assert!(matches!(
        lab.host().agent(&id).await,
        Err(End::Unavailable {
            problem: CrewProblem::ProgramMissing,
            ..
        })
    ));
    let program = lab.python("codex", CODEX);
    let id = lab.agent(HostAgentKind::Codex, &program, None).await;
    let agent = lab.host().agent(&id).await.unwrap();
    let mut spec = lab.spec(TeamMemberRef::Agent(id), fresh("Do it"));
    spec.worktree = lab.dir.path().join("gone");
    let (end, _) = begin(&lab, &agent, spec).ended().await;
    assert!(matches!(end, End::CannotStart { .. }), "{end:?}");
}

#[tokio::test]
async fn antigravity_and_gemini_resume_in_their_own_way() {
    let lab = Lab::new();
    let agy = lab.python(
        "agy",
        r#"
open(LAB + '/agy.calls', 'a').write(json.dumps(sys.argv[1:]) + '\n')
text = sys.stdin.read()
def out(value):
    print(json.dumps(value), flush=True)
out({'event': 'init', 'conversation_id': '01a1d6aa-a4c0-72a2-b06f-ce07465de3e5', 'init': {'model': 'agy-deep'}})
if 'GONE' in text:
    out({'event': 'result', 'result': {'status': 'ERROR', 'error': 'NOT_FOUND (code 404): Requested entity was not found'}})
else:
    out({'event': 'result', 'result': {'status': 'SUCCESS', 'response': 'Done.'}})
"#,
    );
    let mut run = started(&lab, HostAgentKind::Antigravity, &agy, fresh("Do it")).await;
    assert_eq!(run.turn_ended().await.as_deref(), Some("Done."));
    run.send(message("m1", "GONE"), false).await;
    let (end, _) = run.ended().await;
    assert!(matches!(end, End::Transient { .. }), "{end:?}");
    let calls = lab.read("agy.calls");
    assert!(
        calls.lines().nth(1).unwrap().contains("--conversation"),
        "{calls}"
    );

    let gemini = lab.python(
        "gemini",
        r#"
open(LAB + '/gemini.calls', 'a').write(json.dumps(sys.argv[1:]) + '\n')
sys.stdin.read()
def out(value):
    print(json.dumps(value), flush=True)
out({'type': 'init', 'session_id': '01a1d6aa-a4c0-72a2-b06f-ce07465de3e5', 'model': 'gemini-pro'})
out({'type': 'message', 'role': 'assistant', 'content': 'Fixed.'})
out({'type': 'result', 'status': 'success'})
"#,
    );
    let mut run = started(&lab, HostAgentKind::Gemini, &gemini, fresh("Do it")).await;
    assert_eq!(run.turn_ended().await.as_deref(), Some("Fixed."));
    run.send(message("m1", "more"), false).await;
    run.delivered("m1").await;
    run.turn_ended().await;
    assert!(
        lab.read("gemini.calls")
            .lines()
            .nth(1)
            .unwrap()
            .contains("--resume")
    );
}

#[tokio::test]
async fn a_gemini_out_of_quota_is_at_its_limit_until_the_reset_it_names() {
    let lab = Lab::new();
    let gemini = lab.python(
        "gemini",
        r#"
text = sys.stdin.read()
def out(value):
    print(json.dumps(value), flush=True)
out({'type': 'init', 'session_id': '01a1d6aa-a4c0-72a2-b06f-ce07465de3e5', 'model': 'gemini-pro'})
sys.stderr.write('Attempt 1 failed: You have exhausted your capacity on this model.\n')
said = 'You have exhausted your daily quota on this model.' if 'DAILY' in text else 'You have exhausted your capacity on this model. Your quota will reset after 7h38m7s.'
out({'type': 'result', 'status': 'error', 'error': {'type': 'TerminalQuotaError', 'message': '[API Error: ' + said + ']\nPossible quota limitations in place or slow response times detected.'}})
sys.exit(1)
"#,
    );
    let run = started(&lab, HostAgentKind::Gemini, &gemini, fresh("Do it")).await;
    let (end, _) = run.ended().await;
    let End::Limit {
        until: Some(until), ..
    } = end
    else {
        panic!("{end:?}");
    };
    // The minute added, and the seconds the run itself took.
    let left = until.duration_since(jiff::Timestamp::now()).as_secs();
    let named = 7 * 3600 + 38 * 60 + 7 + 60;
    assert!((named - 60..=named).contains(&left), "{left} s");

    let run = started(&lab, HostAgentKind::Gemini, &gemini, fresh("DAILY")).await;
    let (end, _) = run.ended().await;
    assert!(matches!(end, End::Limit { until: None, .. }), "{end:?}");
}

#[tokio::test]
async fn a_custom_program_runs_its_task_again_with_what_it_answered() {
    let lab = Lab::new();
    let program = lab.shell(
        "custom",
        r#"cat > "$LAB/in.tmp"; cat "$LAB/in.tmp" >> "$LAB/in"; grep -q FAIL "$LAB/in.tmp" && { echo 'no api key' >&2; exit 2; }
echo 'working'; echo 'warn' >&2; echo 'All done.'"#,
    );
    let mut run = started(&lab, HostAgentKind::Custom, &program, fresh("Do it")).await;
    assert_eq!(run.started().await, None, "it keeps no conversation");
    let text = run.turn_ended().await.unwrap();
    assert!(text.ends_with("All done."), "{text}");
    run.until("its errors", |output| {
        matches!(output, Output::Items(items) if items.iter().any(|item| matches!(
            item,
            cm_proto::TeamJobItem::Output { stream: TeamOutputStream::Stderr, .. }
        )))
    })
    .await;
    run.send(message("m1", "and more"), false).await;
    run.delivered("m1").await;
    run.turn_ended().await;
    let read = lab.read("in");
    assert!(
        read.contains("What you reported last time") && read.contains("and more"),
        "{read}"
    );
    run.send(message("m2", "FAIL"), false).await;
    let (end, _) = run.ended().await;
    assert!(
        matches!(
            end,
            End::Unavailable {
                problem: CrewProblem::SignedOut,
                ..
            }
        ),
        "{end:?}"
    );
}

#[tokio::test]
async fn a_silent_program_is_told_of_once_for_each_silence_and_goes_on() {
    use crate::team::watchdog::{PATIENCE, Patience};
    PATIENCE.with(|patience| {
        patience.set(Some(Patience {
            between_steps: Duration::from_millis(300),
            during_step: Duration::from_millis(300),
        }));
    });
    let is_silence = |output: &Output| matches!(output, Output::Silent { .. });
    let lab = Lab::new();
    let program = lab.python("codex", CODEX);
    let mut run = started(&lab, HostAgentKind::Codex, &program, fresh("SLOW UNTIL")).await;
    run.until("a silence", is_silence).await;
    tokio::time::sleep(Duration::from_millis(900)).await;
    // Its output ends the silence; the next one is told again.
    std::fs::write(lab.dir.path().join("go"), "").unwrap();
    run.until("the next silence", is_silence).await;
    run.input.send(Input::Stop).await.unwrap();
    let (end, rest) = run.ended().await;
    assert_eq!(end, End::Stopped);
    assert!(!rest.iter().any(is_silence), "{rest:?}");
}

#[tokio::test]
async fn messages_in_the_prompt_are_read_once_the_program_says_anything() {
    let lab = Lab::new();
    let codex = lab.python("codex", CODEX);
    let run = started_carrying(&lab, HostAgentKind::Codex, &codex, "NOSTART").await;
    let (end, rest) = run.ended().await;
    assert!(matches!(end, End::CannotStart { .. }), "{end:?}");
    assert!(!is_delivered(&rest, "m1"));
    let mut run = started_carrying(&lab, HostAgentKind::Codex, &codex, "SLOW").await;
    run.delivered("m1").await;

    let failing = lab.shell("failing", "cat > /dev/null; echo broken >&2; exit 3");
    let run = started_carrying(&lab, HostAgentKind::Custom, &failing, "Do it").await;
    let (_, rest) = run.ended().await;
    assert!(!is_delivered(&rest, "m1"));
    let custom = lab.shell("custom", "cat > /dev/null; echo done");
    let mut run = started_carrying(&lab, HostAgentKind::Custom, &custom, "Do it").await;
    run.delivered("m1").await;
    assert_eq!(run.turn_ended().await.as_deref(), Some("done"));
}

#[tokio::test]
async fn a_program_without_conversations_has_none_to_go_on_with() {
    let lab = Lab::new();
    let custom = lab.shell("custom", "cat > /dev/null; echo done");
    let run = started(&lab, HostAgentKind::Custom, &custom, resume(None)).await;
    let (end, _) = run.ended().await;
    assert!(matches!(end, End::ConversationGone { .. }), "{end:?}");
}
