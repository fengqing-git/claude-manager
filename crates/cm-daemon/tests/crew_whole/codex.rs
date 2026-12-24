//! A Codex the test plays: `codex app-server` as 0.163.0 speaks it. Each run keeps a folder of
//! its own; a turn goes on until the test says how it ends.

use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::time::Duration;

use serde_json::Value;

use crate::common::{WAIT, patience};

/// Each run is `runs/<task>-<n>`: `thread` (how it opened), `asked` (every request), and what
/// the test writes: `say` (the turn ends with these words), `limit` (it ends at the usage
/// limit), `tool` (a command begins; it ends once `tool-done` is there).
const SCRIPT: &str = r#"#!/usr/bin/python3 -I
import json, os, queue, sys, threading, uuid
LAB = '__LAB__'
if '--version' in sys.argv:
    print('codex-cli 0.163.0'); sys.exit(0)
if sys.argv[1:2] != ['app-server']:
    sys.exit(0 if sys.argv[1:2] == ['login'] else 1)
given = queue.Queue()
def read():
    for line in sys.stdin:
        given.put(json.loads(line))
    given.put(None)
threading.Thread(target=read, daemon=True).start()
def out(value):
    print(json.dumps(value), flush=True)
run, thread, turns, is_running, has_tool = None, None, 0, False, False
def notice(method, **params):
    out({'method': method, 'params': {'threadId': thread, **params}})
def item(value, done):
    notice('item/completed' if done else 'item/started', turnId='t%d' % turns, item=value)
def user(params):
    value = {'type': 'userMessage', 'id': 'u', 'clientId': params.get('clientUserMessageId'), 'content': params['input']}
    item(value, False); item(value, True)
def command(done):
    item({'type': 'commandExecution', 'id': 'c1', 'command': "/bin/zsh -lc 'just test'", 'status': 'completed' if done else 'inProgress', 'aggregatedOutput': None, 'exitCode': 0 if done else None}, done)
def complete(status, error=None):
    global is_running
    is_running = False
    notice('turn/completed', turn={'id': 't%d' % turns, 'items': [], 'status': status, 'error': error, 'durationMs': 5})
def take(name):
    path = run and os.path.join(run, name)
    if not path or not os.path.exists(path):
        return None
    text = open(path).read()
    os.remove(path)
    return text
def open_run(params, how):
    global run
    args = params['config']['mcp_servers.task']['args']
    n = 1
    while True:
        run = os.path.join(LAB, 'runs', '%s-%d' % (args[1], n))
        try:
            os.mkdir(run); break
        except FileExistsError:
            n += 1
    opened = {'how': how, 'thread': thread, 'cwd': params['cwd'], 'token': args[2], 'instructions': params['developerInstructions']}
    open(run + '/thread.tmp', 'w').write(json.dumps(opened))
    os.rename(run + '/thread.tmp', run + '/thread')
while True:
    try:
        message = given.get(timeout=0.03)
    except queue.Empty:
        if is_running and not has_tool and take('tool') is not None:
            has_tool = True
            command(False)
        if has_tool and take('tool-done') is not None:
            has_tool = False
            command(True)
        said = take('say') if is_running else None
        if said is not None:
            item({'type': 'agentMessage', 'id': 'a', 'text': said, 'phase': None, 'questions': None}, True)
            complete('completed')
        if is_running and take('limit') is not None:
            notice_ = {'limitId': 'codex', 'primary': {'usedPercent': 100.0, 'windowDurationMins': 300, 'resetsAt': 1900000000}, 'secondary': None, 'rateLimitReachedType': 'rate_limit_reached'}
            out({'method': 'account/rateLimits/updated', 'params': {'rateLimits': notice_}})
            complete('failed', {'message': 'You have hit your usage limit.', 'codexErrorInfo': 'usageLimitExceeded', 'additionalDetails': None, 'misalignment': None})
        continue
    if message is None:
        break
    method, params, id = message.get('method'), message.get('params') or {}, message.get('id')
    if method == 'initialize':
        out({'id': id, 'result': {'userAgent': 'fake'}})
    elif method == 'model/list':
        out({'id': id, 'result': {'data': [], 'nextCursor': None}})
    elif method in ('thread/start', 'thread/resume'):
        thread = params.get('threadId') or str(uuid.uuid4())
        open_run(params, method)
        out({'id': id, 'result': {'thread': {'id': thread}, 'model': 'gpt-x'}})
    elif method == 'turn/start':
        turns += 1
        is_running = True
        open(run + '/asked', 'a').write(json.dumps(message) + '\n')
        out({'id': id, 'result': {'turn': {'id': 't%d' % turns, 'status': 'inProgress'}}})
        notice('turn/started', turn={'id': 't%d' % turns})
        user(params)
    elif method == 'turn/steer':
        open(run + '/asked', 'a').write(json.dumps(message) + '\n')
        out({'id': id, 'result': {'turnId': params['expectedTurnId']}})
        user(params)
    elif method == 'turn/interrupt':
        open(run + '/asked', 'a').write(json.dumps(message) + '\n')
        out({'id': id, 'result': {}})
        complete('interrupted')
    elif id is not None and method:
        out({'id': id, 'error': {'code': -32600, 'message': 'chatgpt authentication required'}})
"#;

pub struct Codex {
    lab: PathBuf,
}

impl Codex {
    /// Puts it in `lab`, kept across the daemon's restarts.
    pub fn install(lab: &Path) -> Self {
        std::fs::create_dir_all(lab.join("runs")).unwrap();
        let codex = Self {
            lab: lab.to_owned(),
        };
        let script = SCRIPT.replace("__LAB__", lab.to_str().unwrap());
        std::fs::write(codex.program(), script).unwrap();
        let mode = std::fs::Permissions::from_mode(0o755);
        std::fs::set_permissions(codex.program(), mode).unwrap();
        codex
    }

    pub fn program(&self) -> PathBuf {
        self.lab.join("codex")
    }

    /// The runs there were.
    pub fn runs(&self) -> Vec<String> {
        std::fs::read_dir(self.lab.join("runs"))
            .unwrap()
            .map(|entry| entry.unwrap().file_name().to_string_lossy().into_owned())
            .collect()
    }

    /// Run `n` (from 1) of `task`, once its thread is open and its first turn runs.
    pub async fn run(&self, task: &str, n: u32) -> CodexRun {
        let dir = self.lab.join("runs").join(format!("{task}-{n}"));
        let found = tokio::time::timeout(patience(), async {
            loop {
                let opened = std::fs::read_to_string(dir.join("thread")).ok();
                if let Some(opened) = opened.filter(|_| dir.join("asked").exists()) {
                    return serde_json::from_str::<Value>(&opened).unwrap();
                }
                tokio::time::sleep(Duration::from_millis(20)).await;
            }
        });
        let opened = found
            .await
            .unwrap_or_else(|_| panic!("run {n} of {task} starts"));
        CodexRun {
            dir,
            task: task.into(),
            opened,
        }
    }
}

pub struct CodexRun {
    dir: PathBuf,
    task: String,
    opened: Value,
}

impl CodexRun {
    /// `thread/start` or `thread/resume`.
    pub fn how(&self) -> &str {
        self.opened["how"].as_str().unwrap()
    }

    pub fn thread(&self) -> &str {
        self.opened["thread"].as_str().unwrap()
    }

    pub fn instructions(&self) -> &str {
        self.opened["instructions"].as_str().unwrap()
    }

    /// The server of its task, as `cm team-task` names it.
    pub fn server(&self) -> String {
        let token = self.opened["token"].as_str().unwrap();
        format!("builtin:task/{}/{token}", self.task)
    }

    /// The turn under way ends as the test says: `say`, `limit`; or `tool`, `tool-done`.
    pub fn tell(&self, what: &str, words: &str) {
        let path = self.dir.join(format!("{what}.tmp"));
        std::fs::write(&path, words).unwrap();
        std::fs::rename(&path, self.dir.join(what)).unwrap();
    }

    /// Every request of its turns, in order: the method and its words.
    pub fn asked(&self) -> Vec<(String, String)> {
        let text = std::fs::read_to_string(self.dir.join("asked")).unwrap_or_default();
        text.lines()
            .map(|line| {
                let message: Value = serde_json::from_str(line).unwrap();
                let words = message["params"]["input"]
                    .as_array()
                    .map(|items| {
                        items
                            .iter()
                            .filter_map(|item| item["text"].as_str())
                            .collect::<Vec<_>>()
                            .join(" ")
                    })
                    .unwrap_or_default();
                (message["method"].as_str().unwrap().to_owned(), words)
            })
            .collect()
    }

    /// Waits until it is given `words`; the method that brought them.
    pub async fn given(&self, words: &str) -> String {
        tokio::time::timeout(WAIT, async {
            loop {
                let asked = self.asked();
                if let Some((method, _)) = asked.iter().find(|(_, text)| text.contains(words)) {
                    return method.clone();
                }
                tokio::time::sleep(Duration::from_millis(20)).await;
            }
        })
        .await
        .unwrap_or_else(|_| panic!("it is given {words:?}: {:?}", self.asked()))
    }

    pub async fn interrupted(&self) {
        let is_interrupt = |(method, _): &(String, String)| method == "turn/interrupt";
        tokio::time::timeout(WAIT, async {
            while !self.asked().iter().any(is_interrupt) {
                tokio::time::sleep(Duration::from_millis(20)).await;
            }
        })
        .await
        .expect("its turn is interrupted");
    }
}
