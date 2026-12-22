//! The results table: rows per scenario, speed-ups against cm-ssh, machine details.

use std::time::Duration;

use cm_ssh::{Pool, PoolOptions};

use crate::{Args, Bench, tools};

#[derive(Clone)]
pub struct Row {
    pub scenario: String,
    pub rtt: u64,
    pub tool: String,
    pub time: Duration,
    pub bytes: Option<u64>,
    pub note: String,
}

pub struct Report {
    rows: Vec<Row>,
    ciphers: Vec<String>,
    runs: usize,
}

impl Report {
    pub fn new(args: &Args) -> Self {
        Self {
            rows: Vec::new(),
            ciphers: Vec::new(),
            runs: args.runs,
        }
    }

    pub fn extend(&mut self, rows: Vec<Row>) {
        for row in &rows {
            eprintln!(
                "  {:<28} {:>3} ms  {:<16} {:>9.3} s",
                row.scenario,
                row.rtt,
                row.tool,
                row.time.as_secs_f64()
            );
        }
        self.rows.extend(rows);
    }

    pub async fn ciphers(&mut self, bench: &Bench) {
        if !self.ciphers.is_empty() {
            return;
        }
        let pool = Pool::new(PoolOptions::default());
        let connection = pool
            .get("bench", |_| async { Ok(bench.route.clone()) })
            .await
            .unwrap();
        self.ciphers
            .push(format!("cm-ssh: `{}`", connection.cipher()));
        self.ciphers.push(format!(
            "system ssh/scp/sftp/rsync: `{}`",
            bench.target.negotiated_cipher()
        ));
    }

    pub fn markdown(&self) -> String {
        let mut out = String::new();
        out.push_str(&format!(
            "- Machine: {} ({} cores, {} GiB), {}\n- OpenSSH: {} (client and the throwaway sshd), rsync: {}\n- Ciphers: {}\n- Best of {} runs per cell; every copy verified with SHA-256 afterwards. Ours includes opening its connections (cold pool).\n\n",
            sysctl("machdep.cpu.brand_string"),
            sysctl("hw.ncpu"),
            sysctl("hw.memsize").parse::<u64>().unwrap_or(0) >> 30,
            tools::version("sw_vers", "-productVersion").replace('\n', " "),
            tools::version("ssh", "-V"),
            tools::version("rsync", "--version"),
            self.ciphers.join(", "),
            self.runs,
        ));
        let mut scenarios: Vec<&str> = Vec::new();
        for row in &self.rows {
            if !scenarios.contains(&row.scenario.as_str()) {
                scenarios.push(&row.scenario);
            }
        }
        for scenario in scenarios {
            out.push_str(&format!("### {scenario}\n\n| RTT | tool | time | MB/s | ours vs this |\n|---:|---|---:|---:|---:|\n"));
            let rows: Vec<&Row> = self
                .rows
                .iter()
                .filter(|row| row.scenario == scenario)
                .collect();
            for row in &rows {
                let ours = rows
                    .iter()
                    .find(|other| other.rtt == row.rtt && other.tool.starts_with("cm-ssh"))
                    .map(|other| other.time);
                let speedup = match ours {
                    Some(ours) if !row.tool.starts_with("cm-ssh") => {
                        format!("{:.1}×", row.time.as_secs_f64() / ours.as_secs_f64())
                    }
                    _ => "—".to_owned(),
                };
                let rate = row
                    .bytes
                    .map(|bytes| format!("{:.0}", bytes as f64 / 1e6 / row.time.as_secs_f64()))
                    .unwrap_or_else(|| "—".to_owned());
                let note = if row.note.is_empty() {
                    String::new()
                } else {
                    format!(" ({})", row.note)
                };
                out.push_str(&format!(
                    "| {} ms | {}{} | {} | {} | {} |\n",
                    row.rtt,
                    row.tool,
                    note,
                    format_time(row.time),
                    rate,
                    speedup
                ));
            }
            out.push('\n');
        }
        out
    }
}

fn format_time(time: Duration) -> String {
    if time < Duration::from_secs(1) {
        format!("{:.0} ms", time.as_secs_f64() * 1000.0)
    } else {
        format!("{:.2} s", time.as_secs_f64())
    }
}

fn sysctl(name: &str) -> String {
    tools::sysctl(name)
}
