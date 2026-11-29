//! Workers the test plays: one script stands in for Claude Code in the simulated accounts
//! (`cm_daemon::SCRIPTED_CLAUDE`) and for Codex on this computer. Each run records its
//! arguments, folder and input in a folder of its own and then does only what the test
//! writes to it: print lines, or exit.

use std::collections::HashSet;
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::time::Duration;

use serde_json::{Value, json};
use tokio::time::Instant;

/// How long a test waits for a run to appear or to say something.
pub const RUN_WAIT: Duration = Duration::from_secs(120);
const POLL: Duration = Duration::from_millis(25);

/// `say` prints the rest of the command file; `exit` ends with the code on its second line.
/// Claude Code reading stream-json ends by itself once its input closes after a turn ended
/// (its last words a `result`), as the real one does; input that closes mid-turn leaves it
/// working until the turn ends or a signal stops it. SIGINT ends it with 130, SIGTERM 143 and
/// SIGHUP 129, like the real programs, whatever the test was started with: a shell's background
/// job ignores SIGINT, and a shell script could not trap it then, nor reliably while it waits
/// for a command of its own.
const SCRIPT: &str = r#"#!/usr/bin/perl
use strict;
use warnings;
use Cwd qw(getcwd);
use File::Temp qw(tempdir);
use IO::Handle;
use POSIX ();

my $ctl = '__CTL__';
my ($run, $reader, $status) = (undef, undef, 0);
if (@ARGV && $ARGV[0] eq '--version') { print "codex-cli 0.163.0\n"; exit 0; }
if (@ARGV && $ARGV[0] eq 'login') { exit 0; }
if (@ARGV && $ARGV[0] eq 'app-server') {
    # Codex asked for its models: answered from models.json, when the test wrote one.
    STDOUT->autoflush(1);
    while (my $line = <STDIN>) {
        my ($id) = $line =~ /"id"\s*:\s*(\d+)/ or next;
        if ($line =~ /"method"\s*:\s*"initialize"/) {
            print "{\"id\":$id,\"result\":{}}\n";
        } elsif ($line =~ m{"method"\s*:\s*"model/list"}) {
            my $data = '[]';
            if (open(my $file, '<', "$ctl/models.json")) {
                local $/;
                $data = <$file>;
                close($file);
            }
            chomp $data;
            print "{\"id\":$id,\"result\":{\"data\":$data,\"nextCursor\":null}}\n";
        }
    }
    exit 0;
}
my $live = grep { $_ eq '--input-format' } @ARGV;
$run = tempdir('run.XXXXXX', DIR => "$ctl/runs");

sub put {
    my ($name, $text, $mode) = @_;
    open(my $file, $mode // '>', "$run/$name") or return;
    print $file $text;
    close($file);
}

# Ends once: a signal that comes while the run ends anyway does not cut its ending short.
sub finish {
    $SIG{$_} = 'IGNORE' for qw(INT TERM HUP);
    $status = shift;
    exit $status;
}

for my $signal ([INT => 130], [TERM => 143], [HUP => 129]) {
    my ($name, $code) = @$signal;
    $SIG{$name} = sub { put('signals', "$name\n", '>>'); finish($code); };
}
put('args', join('', map { "$_\0" } @ARGV));
put('cwd', getcwd() . "\n");
put('server', $ENV{FAKE_CLAUDE_TASK_SERVER} // '');
put('pid', "$$\n");
$reader = fork();
if (defined $reader && $reader == 0) {
    # Copies stdin as it comes; the run's signals and output are not its own.
    $SIG{$_} = 'IGNORE' for qw(INT TERM HUP);
    close(STDOUT);
    close(STDERR);
    open(my $copy, '>', "$run/stdin") or POSIX::_exit(1);
    $copy->autoflush(1);
    while (my $line = <STDIN>) { print $copy $line; }
    close($copy);
    put('eof', '');
    POSIX::_exit(0);
}
open(STDIN, '<', '/dev/null') or finish(70);
STDOUT->autoflush(1);
STDERR->autoflush(1);
put('ready', '');
my ($next, $ticks, $turn_ended) = (1, 0, 0);
while (1) {
    # Never outlive the test: its folder goes with it, and no run lasts 20 minutes.
    $ticks++;
    finish(124) unless -d $run && $ticks < 24000;
    my $command = "$run/cmd.$next";
    if (-f $command) {
        $next++;
        open(my $file, '<', $command) or finish(70);
        my @lines = <$file>;
        close($file);
        my $action = shift @lines // '';
        chomp $action;
        my $body = join('', @lines);
        if ($action eq 'say') {
            print STDOUT $body;
            $turn_ended = $body =~ /"type":"result"/ ? 1 : 0;
        } elsif ($action eq 'stderr') {
            print STDERR $body;
        } elsif ($action eq 'exit') {
            my ($code) = $body =~ /(-?\d+)/;
            finish($code // 0);
        }
    } elsif ($live && $turn_ended && -f "$run/eof") {
        finish(0);
    } else {
        select(undef, undef, undef, 0.05);
    }
}

END {
    if (defined $run) {
        kill('KILL', $reader) if $reader;
        put('ended', "$status\n");
        $? = $status;
    }
}
"#;

/// The runs of every installed copy of the script.
pub struct Workers {
    ctl: PathBuf,
    claimed: HashSet<PathBuf>,
}

impl Workers {
    /// What the stand-in for Codex lists as its models when asked (`codex app-server`'s
    /// `model/list` items).
    pub fn offer_models(&self, models: &Value) {
        std::fs::write(self.ctl.join("models.json"), models.to_string()).unwrap();
    }

    /// Installs the script at each of `programs`, its runs kept under `ctl`.
    pub fn install(ctl: &Path, programs: &[&Path]) -> Self {
        std::fs::create_dir_all(ctl.join("runs")).unwrap();
        let script = SCRIPT.replace("__CTL__", ctl.to_str().unwrap());
        for program in programs {
            std::fs::create_dir_all(program.parent().unwrap()).unwrap();
            std::fs::write(program, &script).unwrap();
            std::fs::set_permissions(program, std::fs::Permissions::from_mode(0o755)).unwrap();
        }
        Self {
            ctl: ctl.to_owned(),
            claimed: HashSet::new(),
        }
    }

    /// Runs that started and that no test took yet, oldest first.
    pub fn unclaimed(&self) -> Vec<Run> {
        let mut runs: Vec<(std::time::SystemTime, Run)> = std::fs::read_dir(self.ctl.join("runs"))
            .unwrap()
            .filter_map(Result::ok)
            .map(|entry| entry.path())
            .filter(|dir| dir.join("ready").is_file() && !self.claimed.contains(dir))
            .filter_map(|dir| {
                let at = std::fs::metadata(dir.join("ready")).ok()?.modified().ok()?;
                Some((at, Run::read(dir)))
            })
            .collect();
        runs.sort_by_key(|(at, _)| *at);
        runs.into_iter().map(|(_, run)| run).collect()
    }

    /// Takes the first new run that `matches`, waiting for it.
    pub async fn take(&mut self, what: &str, matches: impl Fn(&Run) -> bool) -> Run {
        let deadline = Instant::now() + RUN_WAIT;
        loop {
            if let Some(run) = self.unclaimed().into_iter().find(|run| matches(run)) {
                self.claimed.insert(run.dir.clone());
                return run;
            }
            assert!(
                Instant::now() < deadline,
                "no run started for {what}; waiting: {:?}",
                self.unclaimed()
                    .iter()
                    .map(|run| run.cwd.display().to_string())
                    .collect::<Vec<_>>()
            );
            tokio::time::sleep(POLL).await;
        }
    }

    /// The new run working on task `job` (in its worktree).
    pub async fn take_job(&mut self, job: &str) -> Run {
        self.take(job, |run| run.is_for(job)).await
    }

    /// Whether a run for `job` starts within `wait`; it stays unclaimed.
    pub async fn starts_within(&self, job: &str, wait: Duration) -> bool {
        let deadline = Instant::now() + wait;
        while Instant::now() < deadline {
            if self.unclaimed().iter().any(|run| run.is_for(job)) {
                return true;
            }
            tokio::time::sleep(POLL).await;
        }
        false
    }

    /// Every run so far, claimed or not, for checks at the end.
    pub fn all(&self) -> Vec<Run> {
        std::fs::read_dir(self.ctl.join("runs"))
            .unwrap()
            .filter_map(Result::ok)
            .map(|entry| entry.path())
            .filter(|dir| dir.join("ready").is_file())
            .map(Run::read)
            .collect()
    }
}

/// One run of the script.
#[derive(Debug)]
pub struct Run {
    pub dir: PathBuf,
    pub args: Vec<String>,
    pub cwd: PathBuf,
    /// The task's `task` server, for runs in an account.
    pub server: Option<String>,
    pub pid: u32,
    next: u32,
}

impl Run {
    fn read(dir: PathBuf) -> Self {
        let args = std::fs::read(dir.join("args")).unwrap();
        let args = args
            .split(|byte| *byte == 0)
            .filter(|part| !part.is_empty())
            .map(|part| String::from_utf8_lossy(part).into_owned())
            .collect();
        let cwd = PathBuf::from(std::fs::read_to_string(dir.join("cwd")).unwrap().trim_end());
        let server = std::fs::read_to_string(dir.join("server"))
            .ok()
            .filter(|server| !server.is_empty());
        let pid = std::fs::read_to_string(dir.join("pid"))
            .unwrap()
            .trim()
            .parse()
            .unwrap();
        let next = (1..)
            .find(|n| !dir.join(format!("cmd.{n}")).exists())
            .unwrap();
        Self {
            dir,
            args,
            cwd,
            server,
            pid,
            next,
        }
    }

    /// Works in the worktree of task `job`.
    pub fn is_for(&self, job: &str) -> bool {
        self.cwd
            .file_name()
            .and_then(|name| name.to_str())
            .is_some_and(|name| name.ends_with(&format!("-{job}")))
    }

    pub fn is_codex(&self) -> bool {
        self.args.first().map(String::as_str) == Some("exec")
    }

    pub fn option(&self, name: &str) -> Option<&str> {
        let at = self.args.iter().position(|arg| arg == name)?;
        self.args.get(at + 1).map(String::as_str)
    }

    /// The conversation it goes on with: `--resume` for Claude Code, `exec resume` for Codex.
    pub fn resumed(&self) -> Option<&str> {
        if self.is_codex() {
            let is_resume = self.args.get(1).map(String::as_str) == Some("resume");
            // `… <session> -`
            return is_resume
                .then(|| self.args.iter().rev().nth(1).map(String::as_str))
                .flatten();
        }
        self.option("--resume")
    }

    /// What it was given on stdin so far.
    pub fn input(&self) -> String {
        std::fs::read_to_string(self.dir.join("stdin")).unwrap_or_default()
    }

    /// The words of its input: stream-json messages' text, or plain text.
    pub fn words(&self) -> String {
        let input = self.input();
        if !self.args.iter().any(|arg| arg == "stream-json")
            || !self.args.iter().any(|arg| arg == "--input-format")
        {
            return input;
        }
        input
            .lines()
            .filter_map(|line| serde_json::from_str::<Value>(line).ok())
            .flat_map(|message| {
                let content = message["message"]["content"].clone();
                match content {
                    Value::String(text) => vec![text],
                    Value::Array(blocks) => blocks
                        .iter()
                        .filter_map(|block| block["text"].as_str().map(str::to_owned))
                        .collect(),
                    _ => Vec::new(),
                }
            })
            .collect::<Vec<_>>()
            .join("\n")
    }

    /// Waits until its input holds `needle`.
    pub async fn heard(&self, needle: &str) -> String {
        let deadline = Instant::now() + RUN_WAIT;
        loop {
            let words = self.words();
            if words.contains(needle) {
                return words;
            }
            assert!(
                Instant::now() < deadline,
                "the run never heard {needle:?}; it heard {words:?}"
            );
            tokio::time::sleep(POLL).await;
        }
    }

    fn command(&mut self, body: &str) {
        let staged = self.dir.join(format!("cmd.{}.tmp", self.next));
        std::fs::write(&staged, body).unwrap();
        std::fs::rename(&staged, self.dir.join(format!("cmd.{}", self.next))).unwrap();
        self.next += 1;
    }

    pub fn say(&mut self, line: Value) {
        self.command(&format!("say\n{line}\n"));
    }

    /// Several lines at once, read in one go: things that happen in the same moment.
    pub fn say_together(&mut self, lines: &[Value]) {
        let body: String = lines.iter().map(|line| format!("{line}\n")).collect();
        self.command(&format!("say\n{body}"));
    }

    pub fn say_stderr(&mut self, text: &str) {
        self.command(&format!("stderr\n{text}\n"));
    }

    pub fn exit(&mut self, code: i32) {
        self.command(&format!("exit\n{code}\n"));
    }

    /// Says its conversation started, as Claude Code's `init` or Codex's `thread.started`.
    pub fn start(&mut self, session: &str) {
        let line = if self.is_codex() {
            json!({"type": "thread.started", "thread_id": session})
        } else {
            json!({"type": "system", "subtype": "init", "session_id": session, "model": "claude-haiku-4-5"})
        };
        self.say(line);
    }

    /// Reports and ends the turn, then exits.
    pub fn report(&mut self, session: &str, text: &str) {
        for line in self.report_lines(session, text) {
            self.say(line);
        }
        self.exit(0);
    }

    /// A step under way, which a pause waits for.
    pub fn step(&mut self, id: &str, command: &str) {
        if self.is_codex() {
            self.say(json!({"type": "item.started", "item": {"id": id, "type": "command_execution", "command": command}}));
        } else {
            self.say(json!({"type": "assistant", "message": {"content": [{"type": "tool_use", "id": id, "name": "Bash", "input": {"command": command}}]}}));
        }
    }

    pub fn step_done(&mut self, id: &str) {
        let line = self.step_done_line(id);
        self.say(line);
    }

    /// What the end of step `id` reads like.
    pub fn step_done_line(&self, id: &str) -> Value {
        if self.is_codex() {
            json!({"type": "item.completed", "item": {"id": id, "type": "command_execution", "command": "true", "exit_code": 0}})
        } else {
            json!({"type": "user", "message": {"content": [{"type": "tool_result", "tool_use_id": id, "content": "ok"}]}})
        }
    }

    /// What reporting `text` and ending the turn reads like.
    pub fn report_lines(&self, session: &str, text: &str) -> Vec<Value> {
        if self.is_codex() {
            vec![
                json!({"type": "item.completed", "item": {"id": "m1", "type": "agent_message", "text": text}}),
                json!({"type": "turn.completed", "usage": {"input_tokens": 10, "output_tokens": 5}}),
            ]
        } else {
            vec![
                json!({"type": "result", "subtype": "success", "is_error": false, "result": text, "session_id": session, "usage": {"input_tokens": 10, "output_tokens": 5}}),
            ]
        }
    }

    /// Signals it received, in order (`INT`, `TERM`, `HUP`).
    pub fn signals(&self) -> Vec<String> {
        std::fs::read_to_string(self.dir.join("signals"))
            .unwrap_or_default()
            .lines()
            .map(str::to_owned)
            .collect()
    }

    /// Its exit status once it ended.
    pub fn ended(&self) -> Option<i32> {
        std::fs::read_to_string(self.dir.join("ended"))
            .ok()?
            .trim()
            .parse()
            .ok()
    }

    pub async fn until_ended(&self) -> i32 {
        let deadline = Instant::now() + RUN_WAIT;
        loop {
            if let Some(status) = self.ended() {
                return status;
            }
            assert!(
                Instant::now() < deadline,
                "the run in {} did not end",
                self.cwd.display()
            );
            tokio::time::sleep(POLL).await;
        }
    }

    /// Ends the run and whatever it started (its process group), if it still runs.
    pub fn kill(&self) {
        if self.is_alive() {
            let group = nix::unistd::Pid::from_raw(i32::try_from(self.pid).unwrap());
            let _ = nix::sys::signal::killpg(group, nix::sys::signal::Signal::SIGKILL);
        }
    }

    /// The process still runs (it may not have recorded its end when it was killed).
    pub fn is_alive(&self) -> bool {
        self.ended().is_none()
            && nix::sys::signal::kill(
                nix::unistd::Pid::from_raw(i32::try_from(self.pid).unwrap()),
                None,
            )
            .is_ok()
    }
}
