//! The `cm` binary inside a pseudo-terminal, as a person would run it.

use std::io::{Read, Write};
use std::path::Path;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use portable_pty::{Child, CommandBuilder, MasterPty, PtySize, native_pty_system};

use super::{TestDaemon, cm_binary};

pub const WAIT: Duration = Duration::from_secs(10);

pub struct Terminal {
    output: Arc<Mutex<Vec<u8>>>,
    writer: Box<dyn Write + Send>,
    master: Box<dyn MasterPty + Send>,
    child: Box<dyn Child + Send + Sync>,
    reader: std::thread::JoinHandle<()>,
}

impl Terminal {
    pub fn run(daemon: &TestDaemon, cwd: &Path, args: &[&str]) -> Self {
        Self::run_with(daemon, cwd, args, &[])
    }

    pub fn run_with(daemon: &TestDaemon, cwd: &Path, args: &[&str], env: &[(&str, &str)]) -> Self {
        let own = daemon.env();
        let own = own.iter().map(|(key, value)| (&**key, &**value));
        Self::run_in(cwd, args, own.chain(env.iter().copied()))
    }

    /// Whatever daemon `env` leads to.
    pub fn run_in<'a>(
        cwd: &Path,
        args: &[&str],
        env: impl IntoIterator<Item = (&'a str, &'a str)>,
    ) -> Self {
        let pair = native_pty_system()
            .openpty(PtySize {
                rows: 24,
                cols: 80,
                pixel_width: 0,
                pixel_height: 0,
            })
            .unwrap();
        let mut builder = CommandBuilder::new(cm_binary());
        builder.args(args);
        builder.cwd(cwd);
        builder.env("TERM", "xterm-256color");
        for (key, value) in env {
            builder.env(key, value);
        }
        let child = pair.slave.spawn_command(builder).unwrap();
        drop(pair.slave);
        let mut reader = pair.master.try_clone_reader().unwrap();
        let writer = pair.master.take_writer().unwrap();
        let output = Arc::new(Mutex::new(Vec::new()));
        let sink = Arc::clone(&output);
        let reader = std::thread::spawn(move || {
            let mut buffer = [0; 4096];
            while let Ok(len @ 1..) = reader.read(&mut buffer) {
                sink.lock().unwrap().extend_from_slice(&buffer[..len]);
            }
        });
        Self {
            output,
            writer,
            master: pair.master,
            child,
            reader,
        }
    }

    pub fn text(&self) -> String {
        String::from_utf8_lossy(&self.output.lock().unwrap()).into_owned()
    }

    pub async fn wait_for(&self, needle: &str) {
        let deadline = tokio::time::Instant::now() + WAIT;
        while !self.text().contains(needle) {
            assert!(
                tokio::time::Instant::now() < deadline,
                "never saw {needle:?} in {:?}",
                self.text()
            );
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
    }

    pub fn send(&mut self, bytes: &[u8]) {
        self.writer.write_all(bytes).unwrap();
        self.writer.flush().unwrap();
    }

    pub fn resize(&self, rows: u16, cols: u16) {
        self.master
            .resize(PtySize {
                rows,
                cols,
                pixel_width: 0,
                pixel_height: 0,
            })
            .unwrap();
    }

    /// The exit code and everything the terminal showed, once the program has ended and
    /// its last output has been read.
    pub async fn finish(mut self) -> (u32, String) {
        tokio::task::spawn_blocking(move || {
            let code = self.child.wait().unwrap().exit_code();
            drop(self.writer);
            drop(self.master);
            self.reader.join().unwrap();
            (
                code,
                String::from_utf8_lossy(&self.output.lock().unwrap()).into_owned(),
            )
        })
        .await
        .unwrap()
    }

    pub async fn exit_code(mut self) -> u32 {
        tokio::task::spawn_blocking(move || self.child.wait().unwrap().exit_code())
            .await
            .unwrap()
    }
}
