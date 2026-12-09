//! The 桌面版 smoothness lines the app and its Mac desktop helpers wrote lately
//! (`docs/claude-desktop.md`〈順暢度統計〉), added to the report's diagnostic info: a report
//! about a slow window then carries them even when its logs are left out, and the helpers' own
//! logs are not attached at all. Only lines of the exact shape the shell writes are taken, and
//! only their `key=value` numbers: the page's own messages land in the same log.

use std::cmp::Reverse;
use std::collections::BinaryHeap;
use std::path::Path;
use std::time::SystemTime;

use jiff::Timestamp;

use super::{collect, stage};

/// What follows a line's time and its first space when the shell's `frame_stats` module wrote it
/// (`logging.rs` right-aligns the level in five columns).
const PREFIX: &str = " INFO claude_manager::desktop::frame_stats: desktop frame stats ";
const KEPT_LINES: usize = 40;
/// The newest part of each log that is searched.
const TAIL_BYTES: u64 = 2 << 20;
const MAX_TOKENS: usize = 40;
const MAX_VALUE: usize = 24;
/// The keys the shell writes (`desktop/frame_stats/window.rs`, docs/claude-desktop.md).
const KEYS: [&str; 20] = [
    "window",
    "secs",
    "frames",
    "busy",
    "fps",
    "kib",
    "mpx",
    "size",
    "late",
    "superseded",
    "inputs",
    "unanswered",
    "gap",
    "turn",
    "shell",
    "page",
    "work",
    "paint",
    "drawn",
    "input",
];

/// `summary` with the newest lines appended, oldest first; unchanged without any. Blocking.
pub(super) fn with_recent(summary: String, log_dir: &Path, now: SystemTime) -> String {
    let lines = recent(log_dir, now);
    if lines.is_empty() {
        return summary;
    }
    let mut text = summary;
    text.push_str("\n\ndesktop frame stats (newest last):\n");
    for line in lines {
        text.push_str(&line);
        text.push('\n');
    }
    text
}

fn recent(log_dir: &Path, now: SystemTime) -> Vec<String> {
    let Ok(since) = Timestamp::try_from(now.checked_sub(collect::RECENT).unwrap_or(now)) else {
        return Vec::new();
    };
    // The newest KEPT_LINES, smallest on top.
    let mut newest: BinaryHeap<Reverse<(Timestamp, String)>> = BinaryHeap::new();
    let logs = collect::listed(log_dir)
        .into_iter()
        .filter(|(name, _, modified)| {
            (name.starts_with("gui") || name.starts_with("desktop-"))
                && name.ends_with(".log")
                && collect::is_recent(*modified, now)
        });
    for (_, path, _) in logs {
        let Ok(Some(text)) = stage::log_tail(&path, TAIL_BYTES) else {
            continue;
        };
        for entry in text.lines().filter_map(|line| parse(line, since)) {
            newest.push(Reverse(entry));
            if newest.len() > KEPT_LINES {
                newest.pop();
            }
        }
    }
    let mut lines: Vec<(Timestamp, String)> =
        newest.into_iter().map(|Reverse(entry)| entry).collect();
    lines.sort();
    lines.into_iter().map(|(_, line)| line).collect()
}

/// A line as `<time> <numbers>`, when it is one of the shell's and not older than `since`.
fn parse(line: &str, since: Timestamp) -> Option<(Timestamp, String)> {
    let (time, rest) = line.split_once(' ')?;
    let numbers = rest.strip_prefix(PREFIX)?;
    let at: Timestamp = time.parse().ok()?;
    if at < since {
        return None;
    }
    let tokens: Vec<&str> = numbers.split(' ').collect();
    if tokens.len() > MAX_TOKENS || !tokens.iter().all(|token| is_number(token)) {
        return None;
    }
    Some((at, format!("{at} {numbers}")))
}

/// `key=value`: one of the shell's keys and a value of what its numbers use: digits, `.`, `/`
/// (median/95th), `x` and `@` (a buffer size and its scale, `2560x1550@1.25`), `s` (seconds)
/// and `-` (no samples).
fn is_number(token: &str) -> bool {
    let Some((key, value)) = token.split_once('=') else {
        return false;
    };
    KEYS.contains(&key)
        && (1..=MAX_VALUE).contains(&value.len())
        && value
            .bytes()
            .all(|byte| byte.is_ascii_digit() || b"./x@s-".contains(&byte))
}

#[cfg(test)]
mod tests {
    use std::fs;
    use std::time::Duration;

    use super::*;

    fn time(minutes_ago: u64) -> String {
        let at = SystemTime::now() - Duration::from_secs(minutes_ago * 60);
        Timestamp::try_from(at)
            .unwrap()
            .strftime("%Y-%m-%dT%H:%M:%S%.6fZ")
            .to_string()
    }

    fn stat(time: &str, window: u32) -> String {
        format!("{time} {PREFIX}window={window} fps=60.0 size=2400x1600@2 gap=16.9/23.0 input=-\n")
    }

    fn numbers(line: &str) -> &str {
        line.split_once(' ').unwrap().1
    }

    #[test]
    fn appends_the_newest_lines_of_the_app_and_helper_logs() {
        let dir = tempfile::tempdir().unwrap();
        let (first, second, third) = (time(30), time(20), time(10));
        let gui = [
            stat(&first, 1),
            format!("{} INFO claude_manager::shell: started\n", time(25)),
            stat(&third, 1),
        ]
        .concat();
        fs::write(dir.path().join("gui.log"), gui).unwrap();
        fs::write(dir.path().join("desktop-01a1f7d2.log"), stat(&second, 2)).unwrap();
        // The daemon's logs and others are not the app's.
        fs::write(dir.path().join("daemon.2026-11-27.log"), stat(&time(15), 9)).unwrap();
        let text = with_recent(
            "Claude Manager 0.1.46".to_owned(),
            dir.path(),
            SystemTime::now(),
        );
        let lines: Vec<&str> = text.lines().collect();
        assert_eq!(
            lines[..3],
            [
                "Claude Manager 0.1.46",
                "",
                "desktop frame stats (newest last):"
            ]
        );
        let windows: Vec<&str> = lines[3..]
            .iter()
            .map(|line| numbers(line).split(' ').next().unwrap())
            .collect();
        assert_eq!(windows, ["window=1", "window=2", "window=1"]);
    }

    #[test]
    fn takes_only_the_shells_own_lines_with_plain_numbers() {
        let since = Timestamp::try_from(SystemTime::now() - Duration::from_secs(3600)).unwrap();
        let now = time(1);
        assert!(parse(stat(&now, 1).trim_end(), since).is_some());
        let others = [
            // The page writes through the same log.
            format!(
                "{now}  WARN webview::<anonymous>@http://tauri.localhost/x.js:1:2: desktop frame stats window=1"
            ),
            format!("{now} {PREFIX}window=1 note=<script>"),
            format!("{now} {PREFIX}window=1 fps=60.0 user@example.com"),
            format!("{now} {PREFIX}Window=1"),
            format!("{now} {PREFIX}window=1 password=1"),
            format!("{now} {PREFIX}window=1 fps=60.0 pin=1234"),
            format!("yesterday {PREFIX}window=1"),
            format!("{} {PREFIX}window=1", time(120)),
        ];
        for line in others {
            assert_eq!(parse(&line, since), None, "{line}");
        }
    }

    #[test]
    fn keeps_the_newest_lines_of_the_last_week_only() {
        let dir = tempfile::tempdir().unwrap();
        assert_eq!(
            with_recent("summary".to_owned(), dir.path(), SystemTime::now()),
            "summary"
        );
        let mut log: String = (0..100)
            .rev()
            .map(|minutes| stat(&time(minutes), 1))
            .collect();
        log.push_str(&stat(&time(8 * 24 * 60), 7));
        fs::write(dir.path().join("gui.log"), log).unwrap();
        let lines = recent(dir.path(), SystemTime::now());
        assert_eq!(lines.len(), KEPT_LINES);
        assert!(lines.windows(2).all(|pair| pair[0] < pair[1]));
        assert!(lines.iter().all(|line| !line.contains("window=7")));
    }

    #[test]
    fn keeps_a_line_that_starts_exactly_where_the_tail_does() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("gui.log");
        let kept = stat(&time(1), 2);
        let filler = "x".repeat(TAIL_BYTES as usize);
        fs::write(&path, format!("{}{filler}\n{kept}", stat(&time(2), 1))).unwrap();
        let lines = recent(dir.path(), SystemTime::now());
        assert_eq!(lines.len(), 1);
        assert!(lines[0].ends_with("window=2 fps=60.0 size=2400x1600@2 gap=16.9/23.0 input=-"));
        // The tail starting right at a line keeps that line.
        let exact = TAIL_BYTES as usize - kept.len();
        fs::write(
            &path,
            format!("{}\n{}{kept}", "y".repeat(10), "x".repeat(exact - 1) + "\n"),
        )
        .unwrap();
        let text = stage::log_tail(&path, TAIL_BYTES).unwrap().unwrap();
        assert!(text.starts_with('x') && text.ends_with(&kept));
    }

    #[test]
    fn takes_the_line_the_documentation_shows() {
        let docs = include_str!("../../../../docs/claude-desktop.md");
        let example = docs
            .lines()
            .find(|line| line.starts_with("desktop frame stats window="))
            .expect("docs/claude-desktop.md shows a stats line");
        let numbers = example.strip_prefix("desktop frame stats ").unwrap();
        let since = Timestamp::try_from(SystemTime::now() - Duration::from_secs(3600)).unwrap();
        let line = format!("{} {PREFIX}{numbers}", time(1));
        let (_, kept) = parse(&line, since).expect("the documented line is taken");
        assert!(kept.ends_with(numbers));
        let keys: Vec<_> = numbers
            .split(' ')
            .map(|token| token.split_once('=').unwrap().0)
            .collect();
        assert_eq!(keys, KEYS);
    }

    /// A window at 125 % on Windows: the shell's `desktop/frame_stats/tests.rs` writes this very
    /// line, and the two keep it alike.
    #[test]
    fn takes_an_exact_scale_the_shell_writes() {
        let numbers = "window=3 secs=30 frames=61 busy=1.0s fps=60.0 kib=2 mpx=2.00 \
            size=2560x1550@1.25 late=0 superseded=1 inputs=0 unanswered=0 gap=16.9/16.9 \
            turn=8.1/8.1 shell=- page=- work=- paint=- drawn=- input=-";
        let since = Timestamp::try_from(SystemTime::now() - Duration::from_secs(3600)).unwrap();
        let line = format!("{} {PREFIX}{numbers}", time(1));
        let (_, kept) = parse(&line, since).expect("an exact scale is taken");
        assert!(kept.ends_with(numbers));
        assert!(kept.contains(" size=2560x1550@1.25 "));
    }

    #[test]
    fn refuses_words_in_values() {
        let since = Timestamp::try_from(SystemTime::now() - Duration::from_secs(3600)).unwrap();
        for value in ["abc", "1.0ms", "60e3", "http"] {
            let line = format!("{} {PREFIX}window=1 fps={value}", time(1));
            assert_eq!(parse(&line, since), None, "{value}");
        }
    }

    #[cfg(unix)]
    #[test]
    fn never_follows_a_link() {
        let dir = tempfile::tempdir().unwrap();
        let elsewhere = dir.path().join("elsewhere.txt");
        fs::write(&elsewhere, stat(&time(1), 3)).unwrap();
        std::os::unix::fs::symlink(&elsewhere, dir.path().join("gui.log")).unwrap();
        assert!(recent(dir.path(), SystemTime::now()).is_empty());
    }
}
