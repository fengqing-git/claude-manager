//! `engines`: Claude Code's two places on a real Linux, with the real Claude Code and made-up
//! identities only (`docs/engines.md`): the second place made ready, a session of one sign-in
//! resumed with the other, what Claude Code writes through the links, the sign-in page it asks
//! for, and signing out. Anthropic's hosts are cut off inside Linux first, and a stand-in for the
//! API answers on localhost: no account, no token.

use std::time::Duration;

use anyhow::Context;
use cm_instance::{
    EnginePlace, EngineStanding, InstanceRuntime, Pty, SessionCommand, SessionEvent,
};

use crate::env::Env;
use crate::guest::{self, Terminal};
use crate::timeline::Timeline;

const SESSION: &str = "0f4e2c1a-7b3d-4e5f-8a9b-1c2d3e4f5a6b";
const MOCK: &str = r#"
import http.server, json
class H(http.server.BaseHTTPRequestHandler):
    def log_message(self, *a): pass
    def do_GET(self): self.send_response(404); self.end_headers()
    def do_POST(self):
        self.rfile.read(int(self.headers.get("content-length", 0)))
        open("/tmp/cm-engines-requests", "a").write(self.headers.get("authorization", "-")[:40] + "\n")
        events = [
            ("message_start", {"type": "message_start", "message": {"id": "msg_1", "type": "message", "role": "assistant", "model": "claude-opus-5-5", "content": [], "stop_reason": None, "stop_sequence": None, "usage": {"input_tokens": 1, "output_tokens": 1}}}),
            ("content_block_start", {"type": "content_block_start", "index": 0, "content_block": {"type": "text", "text": ""}}),
            ("content_block_delta", {"type": "content_block_delta", "index": 0, "delta": {"type": "text_delta", "text": "hello"}}),
            ("content_block_stop", {"type": "content_block_stop", "index": 0}),
            ("message_delta", {"type": "message_delta", "delta": {"stop_reason": "end_turn", "stop_sequence": None}, "usage": {"output_tokens": 3}}),
            ("message_stop", {"type": "message_stop"}),
        ]
        out = "".join("event: %s\ndata: %s\n\n" % (name, json.dumps(data)) for name, data in events).encode()
        self.send_response(200)
        self.send_header("content-type", "text/event-stream")
        self.send_header("content-length", str(len(out)))
        self.end_headers()
        self.wfile.write(out)
http.server.ThreadingHTTPServer(("127.0.0.1", 18765), H).serve_forever()
"#;

/// What every Claude Code here runs with.
const QUIET: &str = "ANTHROPIC_BASE_URL=http://127.0.0.1:18765 \
     CLAUDE_CODE_DISABLE_NONESSENTIAL_TRAFFIC=1 DISABLE_AUTOUPDATER=1";

fn identity(folder: &str, config: &str, email: &str, token: &str) -> String {
    format!(
        r#"mkdir -p {folder} && python3 - <<'EOF'
import json, os
from pathlib import Path
path = Path(os.path.expanduser("{config}"))
found = json.loads(path.read_text()) if path.exists() else {{"hasCompletedOnboarding": True, "theme": "dark"}}
found["oauthAccount"] = {{"accountUuid": "11111111-1111-4111-8111-111111111111", "emailAddress": "{email}",
                         "organizationUuid": "22222222-2222-4222-8222-222222222222"}}
path.write_text(json.dumps(found))
path = Path(os.path.expanduser("{folder}/.credentials.json"))
path.write_text(json.dumps({{"claudeAiOauth": {{"accessToken": "sk-ant-oat01-{token}", "refreshToken": "sk-ant-ort01-{token}",
    "expiresAt": 1996221616024, "scopes": ["user:inference", "user:profile"], "subscriptionType": "max"}}}}))
path.chmod(0o600)
EOF"#
    )
}

pub async fn engines(env: &mut Env, runtime: &InstanceRuntime, _: &Timeline) -> anyhow::Result<()> {
    guest::root(
        runtime,
        "printf '127.0.0.1 %s\\n' api.anthropic.com platform.claude.com claude.ai claude.com \
         console.anthropic.com statsig.anthropic.com >> /etc/hosts",
    )
    .await?;
    guest::sh(
        runtime,
        &format!(
            "rm -rf ~/.claude ~/.claude.json ~/.claude-desktop /tmp/cm-engines-requests ~/.local/state/claude-manager/monitor-events.jsonl; \
             mkdir -p ~/work ~/.local/state/claude-manager && \
             echo '{{\"v\":1,\"email\":\"desk@example.com\",\"at\":1}}' > ~/.local/state/claude-manager/desktop-account.json && \
             cat > /tmp/cm-engines-mock.py <<'EOF'\n{MOCK}\nEOF\n\
             (setsid python3 -I /tmp/cm-engines-mock.py >/dev/null 2>&1 &) ; sleep 1"
        ),
    )
    .await?;
    let alone = runtime.sign_ins().await?.engines();
    env.report.check(
        "only Claude Desktop's account: to be authorized in Claude Code's own place",
        matches!(alone.desktop, EngineStanding::NeedsAuthorization { .. })
            && alone.desktop_place == EnginePlace::Own
            && alone.cli == EngineStanding::SignedOut,
        format!("{alone:?}"),
    );
    guest::sh(
        runtime,
        &identity("~/.claude", "~/.claude.json", "cli@example.com", "FAKECLI"),
    )
    .await?;
    let both = runtime.sign_ins().await?.engines();
    env.report.check(
        "another account's sign-in: the second place",
        matches!(both.desktop, EngineStanding::NeedsAuthorization { .. })
            && both.desktop_place == EnginePlace::Second
            && matches!(both.cli, EngineStanding::Ready { .. }),
        format!("{both:?}"),
    );
    let home = guest::sh(runtime, "printf %s \"$HOME\"").await?.stdout;
    let cwd = format!("{home}/work");
    let before = runtime
        .prepare_engine_place(EnginePlace::Second, Some(&cwd), true)
        .await?;
    env.report.check(
        "the second place is made ready, signed in to nothing",
        before.env.len() == 2
            && before
                .signed_in
                .as_ref()
                .is_some_and(|found| !found.is_signed_in),
        format!("{before:?}"),
    );
    guest::sh(
        runtime,
        &identity(
            "~/.claude-desktop",
            "~/.claude-desktop/.claude.json",
            "desk@example.com",
            "FAKEDESK",
        ),
    )
    .await?;
    let ready = runtime
        .prepare_engine_place(EnginePlace::Second, Some(&cwd), true)
        .await?;
    let standing = runtime.sign_ins().await?.engines();
    env.report.check(
        "Claude Code says the second place is the desktop's account",
        ready.signed_in.as_ref().is_some_and(|found| {
            found.is_signed_in && found.email.as_deref() == Some("desk@example.com")
        }) && matches!(standing.desktop, EngineStanding::Ready { .. }),
        format!("{:?} {standing:?}", ready.signed_in),
    );
    let variables: Vec<String> = ready
        .env
        .iter()
        .map(|(name, value)| format!("{name}={value}"))
        .collect();
    let second = variables.join(" ");
    runtime.install_monitor_hooks().await?;
    sessions(env, runtime, &second).await?;
    attributed(env, runtime).await?;
    interactive(env, runtime, &cwd, &second).await?;
    written(env, runtime, &second).await?;
    page(env, runtime, &ready.env).await?;
    signed_out(env, runtime).await
}

/// One conversation, in turn with either sign-in.
async fn sessions(env: &mut Env, runtime: &InstanceRuntime, second: &str) -> anyhow::Result<()> {
    let ran = guest::sh(
        runtime,
        &format!(
            "cd ~/work && {second} {QUIET} ~/.local/bin/claude -p one --session-id {SESSION} --output-format json >/tmp/a 2>&1; \
             {QUIET} ~/.local/bin/claude -p two --resume {SESSION} --output-format json >/tmp/b 2>&1; \
             {second} {QUIET} ~/.local/bin/claude -p three --resume {SESSION} --output-format json >/tmp/c 2>&1; \
             grep -o '\"session_id\":\"[^\"]*\"' /tmp/a /tmp/b /tmp/c | sort -u; \
             cat /tmp/cm-engines-requests; ls ~/.claude/projects/*/; stat -c '%a %n' ~/.claude-desktop ~/.claude-desktop/.claude.json; \
             ls -la ~/.claude-desktop"
        ),
    )
    .await?;
    let has = |text: &str, times: usize| ran.stdout.matches(text).count() == times;
    env.report.check(
        "one conversation goes on with either sign-in, in the same session and file",
        has(&format!("\"session_id\":\"{SESSION}\""), 3)
            && ran.stdout.contains("FAKEDESK")
            && ran.stdout.contains("FAKECLI")
            && has(&format!("{SESSION}.jsonl"), 1),
        ran.stdout.trim().replace('\n', " / "),
    );
    env.report.check(
        "the second place is private",
        ran.stdout.contains("700 ") && ran.stdout.contains("600 "),
        "see above",
    );
    Ok(())
}

/// What the monitoring hook and the plugin say of whose session each prompt's was.
async fn attributed(env: &mut Env, runtime: &InstanceRuntime) -> anyhow::Result<()> {
    let ran = guest::sh(
        runtime,
        r#"python3 - <<'EOF'
import json, os
seen = {"hook": [], "cm": []}
with open(os.path.expanduser("~/.local/state/claude-manager/monitor-events.jsonl")) as lines:
    for line in lines:
        line = json.loads(line)
        if line.get("event") == "UserPromptSubmit":
            seen[line.get("src", "hook")].append(line["desktop"] or "own")
print(*(" ".join(seen[source]) for source in ("hook", "cm")), sep="\n")
EOF"#,
    )
    .await?;
    env.report.check(
        "the monitoring hook and the plugin tell the sessions' sign-ins apart",
        ran.stdout.trim().lines().collect::<Vec<_>>()
            == ["desk@example.com own desk@example.com"; 2],
        format!("{} {}", ran.stdout, ran.stderr)
            .trim()
            .replace('\n', " / "),
    );
    Ok(())
}

/// The terminal a person has: no first-start question in the second place, its sign-in, and the
/// conversation listed once.
async fn interactive(
    env: &mut Env,
    runtime: &InstanceRuntime,
    cwd: &str,
    second: &str,
) -> anyhow::Result<()> {
    guest::sh(
        runtime,
        &format!(
            r#"rm -f /tmp/cm-engines-requests; python3 - <<'EOF'
import json, os
path = os.path.expanduser("~/.claude.json")
found = json.load(open(path))
found.setdefault("projects", {{}})["{cwd}"] = {{"hasTrustDialogAccepted": True}}
json.dump(found, open(path, "w"))
EOF"#
        ),
    )
    .await?;
    runtime
        .prepare_engine_place(EnginePlace::Second, Some(cwd), false)
        .await?;
    let mut terminal = Terminal::open(
        runtime,
        SessionCommand::Exec(vec![
            "sh".into(),
            "-c".into(),
            format!("cd {cwd} && exec env {second} {QUIET} ~/.local/bin/claude"),
        ]),
        "/".into(),
        (120, 40),
    )
    .await?;
    terminal.pump_for(Duration::from_secs(8)).await;
    let open = runtime.open_conversations().await?;
    let first = words(&terminal.text());
    terminal.send(b"say something").await?;
    terminal.pump_for(Duration::from_secs(1)).await;
    terminal.send(b"\r").await?;
    terminal.pump_for(Duration::from_secs(6)).await;
    let after = words(&terminal.text());
    terminal.send(b"\x03\x03").await?;
    terminal.pump_for(Duration::from_secs(2)).await;
    let requests = guest::sh(runtime, "cat /tmp/cm-engines-requests").await?;
    let asks = [
        "trustthisfolder",
        "Selectloginmethod",
        "textstyle",
        "Syntaxtheme",
    ];
    env.report.check(
        "a terminal in the second place asks nothing and works with its sign-in",
        !asks.iter().any(|ask| first.contains(ask))
            && after.contains("hello")
            && requests.stdout.contains("FAKEDESK")
            && !requests.stdout.contains("FAKECLI"),
        format!(
            "{} / {}",
            requests.stdout.trim().replace('\n', " / "),
            first.chars().take(400).collect::<String>()
        ),
    );
    env.report.check(
        "its conversation is seen open",
        open.len() == 1,
        format!("{open:?}"),
    );
    let listed = runtime.list_conversations(&[]).await?;
    env.report.check(
        "the conversations of both sign-ins are listed once",
        listed.transcripts.len() == 2 && !listed.is_partial,
        format!("{} listed", listed.transcripts.len()),
    );
    Ok(())
}

/// The terminal's text without its control sequences and spaces.
fn words(text: &str) -> String {
    let mut words = String::new();
    let mut characters = text.chars();
    while let Some(character) = characters.next() {
        if character == '\u{1b}' {
            match characters.next() {
                Some('[') => {
                    characters.find(|end| ('\u{40}'..='\u{7e}').contains(end));
                }
                Some(']') => {
                    characters.find(|end| matches!(end, '\u{7}' | '\\'));
                }
                _ => {}
            }
        } else if !character.is_whitespace() && !character.is_control() {
            words.push(character);
        }
    }
    words
}

/// What Claude Code writes in the second place goes through the links or stays its own.
async fn written(env: &mut Env, runtime: &InstanceRuntime, second: &str) -> anyhow::Result<()> {
    let ran = guest::sh(
        runtime,
        &format!(
            "mkdir -p ~/mkt/.claude-plugin ~/mkt/plugins/p1/.claude-plugin && \
             echo '{{\"name\":\"m\",\"owner\":{{\"name\":\"t\"}},\"plugins\":[{{\"name\":\"p1\",\"source\":\"./plugins/p1\"}}]}}' > ~/mkt/.claude-plugin/marketplace.json && \
             echo '{{\"name\":\"p1\",\"version\":\"1.0.0\"}}' > ~/mkt/plugins/p1/.claude-plugin/plugin.json && cd ~/work && \
             {second} {QUIET} ~/.local/bin/claude plugin marketplace add ~/mkt; {second} {QUIET} ~/.local/bin/claude plugin install p1@m; \
             {second} {QUIET} ~/.local/bin/claude mcp add -s user srv -- /bin/echo hi; \
             {QUIET} ~/.local/bin/claude plugin list; \
             readlink ~/.claude-desktop/settings.json ~/.claude-desktop/projects; grep -c p1@m ~/.claude/settings.json; \
             ls ~/.claude/plugins; grep -c srv ~/.claude-desktop/.claude.json; grep -c '\"srv\"' ~/.claude.json"
        ),
    )
    .await?;
    env.report.check(
        "plugins and settings are shared through the links, its own configuration is not",
        ran.stdout.contains("/.claude/settings.json")
            && ran.stdout.contains("installed_plugins.json")
            && ran.stdout.trim_end().ends_with("\n0"),
        format!("{} {}", ran.stdout, ran.stderr)
            .trim()
            .replace('\n', " / "),
    );
    Ok(())
}

/// `claude auth login` as the app runs it, given a code it cannot read.
async fn page(
    env: &mut Env,
    runtime: &InstanceRuntime,
    place: &[(String, String)],
) -> anyhow::Result<()> {
    let args = ["auth", "login", "--claudeai", "--email=desk@example.com"];
    let mut session = runtime
        .open_home_session(
            args.map(str::to_owned).to_vec(),
            Pty {
                term: "xterm-256color".into(),
                cols: 400,
                rows: 50,
            },
            place.to_vec(),
        )
        .await?;
    let mut url = None;
    let mut text = String::new();
    let mut is_typed = false;
    let outcome = tokio::time::timeout(Duration::from_secs(60), async {
        while let Some(event) = session.recv().await {
            match event {
                SessionEvent::OpenUrl(opened) => url = Some(opened),
                SessionEvent::Stdout(bytes) => text.push_str(&String::from_utf8_lossy(&bytes)),
                SessionEvent::Exit(_) => break,
                _ => {}
            }
            if !is_typed && url.is_some() && text.contains("Paste code here") {
                is_typed = true;
                text.clear();
                session.input().write("incomplete\r").await?;
            }
            if is_typed && text.contains("\nPaste code here") {
                break;
            }
        }
        anyhow::Ok(())
    })
    .await;
    let _ = session.input().close().await;
    outcome.context("claude auth login did not answer")??;
    let hint = url.as_ref().and_then(|url| {
        url.query_pairs()
            .find(|(name, _)| name == "login_hint")
            .map(|(_, value)| value.into_owned())
    });
    env.report.check(
        "claude auth login asks for its page and for another code",
        url.as_ref()
            .is_some_and(|url| url.path().ends_with("/oauth/authorize"))
            && hint.as_deref() == Some("desk@example.com")
            && text.contains("\nPaste code here"),
        format!(
            "{} {hint:?}; {}",
            url.map(|url| format!("{}{}", url.host_str().unwrap_or(""), url.path()))
                .unwrap_or_default(),
            text.trim().replace('\n', " / ")
        ),
    );
    Ok(())
}

async fn signed_out(env: &mut Env, runtime: &InstanceRuntime) -> anyhow::Result<()> {
    let left = runtime.sign_out_engine_place(EnginePlace::Second).await?;
    let after = runtime.sign_ins().await?.engines();
    env.report.check(
        "signing out of the second place leaves the first alone",
        !left.is_signed_in
            && matches!(after.cli, EngineStanding::Ready { .. })
            && matches!(after.desktop, EngineStanding::NeedsAuthorization { .. }),
        format!("{left:?} {after:?}"),
    );
    Ok(())
}
